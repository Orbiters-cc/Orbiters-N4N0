//! What a person does with the menus, turn by turn, as `vr.rs` drives them, with nothing of SteamVR. Each test here is a workflow that broke in a headset.

use super::panels::{Action, Item, Sheet};
use super::zones::{self, Around, Placed, Zone};
use super::Panels;
use crate::state::Snapshot;
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::menu::Target;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Person {
    panels: Panels,
    snap: Arc<Snapshot>,
    around: Option<Around>,
    /// The library's version, as the service says it: another one has the gallery's list read again.
    library: u64,
    /// One person at a time: the look chosen (modern or retro) was the whole process's, as the app has one, and a retro test on another thread laid All tools out
    /// under a modern one's press, which then missed its tile (two of these failed so beside the hole's retro runs). In tests the look is now each thread's
    /// (`panels::look::chosen`), which also keeps it from the tests that never took this lock (VR1115 flaky); the lock stays for what else these share.
    _alone: std::sync::MutexGuard<'static, ()>,
    /// The time of this person's turns when they keep their own ([`Person::on_a_clock`]).
    at: Option<Instant>,
    /// The size of the sheet's page and head, as Settings' "Size of All tools" makes it in a headset ([`sized`]): 1, as they are.
    sheet_size: f32,
}

/// A turn on a person's own clock: a frame of a Mac's display (120 a second), as its loop has them while a list moves.
const CLOCKED_TURN: Duration = Duration::from_millis(8);

/// Turns of 11 ms the springs get to rest once everything they show is in: 22 s of their time, many times what any part takes.
const AT_REST_TURNS: usize = 2000;
/// How long the other threads' pictures and lists may take before a test calls it a hang.
const AT_REST_HANG: Duration = Duration::from_secs(120);

pub(super) static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// MENU-8: the QR code sheet closed (its head, VRChat's menu closing), or left for another of N4N0's pages, lets the
/// panels' scan go at once; nothing waits for some later page to say so.
#[test]
fn the_qr_code_sheet_closed_or_left_stops_its_scan() {
    use crate::ipc::N4n0Command;
    use orbiters_n4n0::MenuHolder;
    use orbiters_n4n0_core::menu::Target;
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    heard.n4n0.lock().unwrap().clear();
    let snap = person.snap.clone();
    let p = &mut person.panels;
    let qr = |heard: &Heard| heard.n4n0.lock().unwrap().iter().filter_map(|c| match c { N4n0Command::Qr { on, holder } => Some((*on, *holder)), _ => None }).collect::<Vec<_>>();
    p.open_page(Target::Qr, &snap);
    assert_eq!(qr(&heard), [(true, MenuHolder::Panels)]);
    assert_eq!(p.facts.sheet, Some(Sheet::Menu));
    p.close_sheet();
    assert_eq!(qr(&heard), [(true, MenuHolder::Panels), (false, MenuHolder::Panels)], "closed, the scan is let go");
    heard.n4n0.lock().unwrap().clear();
    p.open_page(Target::Qr, &snap);
    p.open_page(Target::Music, &snap);
    // (The panels' menu still stood on the scanner's page after the close: opening it again says stop once more, for
    // nothing it holds.)
    assert_eq!(qr(&heard).last(), Some(&(false, MenuHolder::Panels)), "left for another page");
    assert!(qr(&heard).ends_with(&[(true, MenuHolder::Panels), (false, MenuHolder::Panels)]), "{:?}", qr(&heard));
}

/// verify-r15 B2: on the desktop, the Worlds page left for another tab, or the menu closed, its capture stops turning and is not started again by the turns
/// that follow (the Worlds' own page stays open behind the other tab); back on Worlds it turns again.
#[test]
fn a_world_s_capture_stops_behind_another_tab_and_with_the_menu() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Worlds);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Worlds));
    let gone = std::env::temp_dir().join(format!("orbiters-no-capture-flow-{}", std::process::id()));
    let mut list = crate::overlay::worlds::catalog::parse(r#"{"previews":[{"slot":1,"key":1,"id":1,"worldId":"wrld_00000000-0000-4000-8000-000000000001","name":"W","author":"a","uploader":"b","view":{"position":[0,1,0],"target":[0,1,1]}}],"feedback":{}}"#).unwrap();
    list[0].local = Some(gone);
    person.panels.stage.worlds.as_mut().expect("Worlds' page").chosen_for_test(list, 1);
    person.turns(2);
    let turning = |p: &Person| p.panels.stage.worlds.as_ref().unwrap().turning_for_test();
    assert_eq!(turning(&person), (Some(1), true), "its capture turns on its page");
    person.press(Action::Page(Target::Instances));
    for _ in 0..5 {
        person.turn();
        assert_eq!(turning(&person), (None, false), "nothing turns or reads behind Instances");
    }
    person.press(Action::Worlds);
    person.turns(2);
    let mut again = crate::overlay::worlds::catalog::parse(r#"{"previews":[{"slot":1,"key":1,"id":1,"worldId":"wrld_00000000-0000-4000-8000-000000000001","name":"W","author":"a","uploader":"b","view":{"position":[0,1,0],"target":[0,1,1]}}],"feedback":{}}"#).unwrap();
    again[0].local = Some(std::env::temp_dir().join("orbiters-no-capture-flow-again"));
    let earlier = person.panels.stage.worlds.as_mut().unwrap().chosen_for_test(again, 1);
    // An earlier request finishing after the fixture was installed must leave its world in place.
    earlier.put_for_test(Vec::new());
    person.turns(2);
    assert_eq!(turning(&person), (Some(1), true), "back on Worlds: it turns again");
    person.around = None;
    for _ in 0..3 {
        person.turn();
        assert_eq!(turning(&person), (None, false), "the menu closed: nothing turns behind it");
        assert!(person.panels.stage.worlds.is_some());
    }
}

/// REQUEST15 item 3 fix B1: in VRChat's desktop mode with no SteamVR, an avatar whose older N4N0 hides its screen with the bot has its menu
/// asked for (the Action Menu's Menu toggle, VRChat's wheel open): All tools opens here and the service hears it shows, so the toggle stays on;
/// a toggling request closes it, VRChat's menu going closes it, and an avatar whose screen takes the menu has nothing here.
#[test]
fn the_service_s_menu_request_opens_all_tools_on_the_desktop() {
    use crate::ipc::N4n0Command;
    let (mut person, heard) = Person::heard();
    let opened = |heard: &Heard| heard.n4n0.lock().unwrap().iter().filter_map(|c| match c { N4n0Command::MenuState { open, .. } => Some(*open), _ => None }).collect::<Vec<_>>();
    {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.desktop_mode = true;
        snap.steamvr.running = false;
        snap.n4n0.screen = false;
    }
    person.around = Some(Around::Wheel);
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, None, "nothing asked yet");
    let ask = |person: &mut Person, toggle: bool| {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.menu_request = snap.n4n0.menu_request.wrapping_add(1);
        snap.n4n0.menu_toggle = toggle;
        person.turns(2);
    };
    ask(&mut person, false);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "the Menu toggle opens All tools beside VRChat's wheel");
    assert_eq!(opened(&heard).last(), Some(&true), "and the service hears N4N0's menu shows: {:?}", opened(&heard));
    ask(&mut person, true);
    assert_eq!(person.panels.facts.sheet, None, "a toggling request closes it");
    assert_eq!(opened(&heard).last(), Some(&false));
    ask(&mut person, false);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All));
    person.around = None;
    person.turns(2);
    assert_eq!(opened(&heard).last(), Some(&false), "VRChat's menu closing closes N4N0's menu here");
    // The avatar's screen takes the menu: nothing opens here.
    person.around = Some(Around::Wheel);
    Arc::make_mut(&mut person.snap).n4n0.screen = true;
    person.turns(2);
    ask(&mut person, false);
    assert_eq!(person.panels.facts.sheet, None, "the avatar's screen shows it");
    // In VR (SteamVR runs, VRChat in VR) the SteamVR overlay serves it, not this.
    {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.screen = false;
        snap.n4n0.desktop_mode = false;
        snap.steamvr.running = true;
    }
    ask(&mut person, false);
    assert_eq!(person.panels.facts.sheet, None, "the SteamVR overlay's");
}

/// REQUEST15 fix B2: All tools serving N4N0's menu on the desktop, and the avatar's screen taking the menu back (its older N4N0's bot shown
/// again, the service opening the menu there): the sheet goes and the service hears it closed here, so only the screen has the menu.
#[test]
fn all_tools_gives_n4n0_s_menu_back_to_the_avatar_s_screen() {
    use crate::ipc::N4n0Command;
    let (mut person, heard) = Person::heard();
    let opened = |heard: &Heard| heard.n4n0.lock().unwrap().iter().filter_map(|c| match c { N4n0Command::MenuState { open, .. } => Some(*open), _ => None }).collect::<Vec<_>>();
    {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.desktop_mode = true;
        snap.n4n0.screen = false;
    }
    person.around = Some(Around::Wheel);
    person.turns(2);
    let snap = Arc::make_mut(&mut person.snap);
    snap.n4n0.menu_request = snap.n4n0.menu_request.wrapping_add(1);
    person.turns(2);
    assert_eq!((person.panels.facts.sheet, opened(&heard).last().copied()), (Some(Sheet::All), Some(true)));
    Arc::make_mut(&mut person.snap).n4n0.screen = true;
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None, "the screen has the menu now");
    assert_eq!(opened(&heard).last(), Some(&false), "and the service hears this one closed");
}

/// verify2-r15 S3: on the desktop, Translation's On turns on the reading of VRChat's window too, and Off turns it off; in a headset, On is translation's alone.
#[test]
fn the_desktop_s_translation_on_is_the_desktop_s_own() {
    use super::panels::{Pick, TranslatePick};
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::QuickMenu);
    person.turns(2);
    // The desktop's menus (as `facts_of` says with VRChat in desktop mode).
    person.panels.facts.desktop = true;
    let snap = person.snap.clone();
    person.panels.set(Pick::Translate(TranslatePick::On(true)), &snap);
    person.panels.set(Pick::Translate(TranslatePick::On(false)), &snap);
    let patches = heard.patches.lock().unwrap().clone();
    let on: Vec<_> = patches.iter().filter_map(|p| p.get("translate")).collect();
    assert_eq!(on.len(), 2, "{patches:?}");
    assert_eq!(on[0]["enabled"], true);
    assert_eq!(on[0]["window_on"], true, "on on the desktop: VRChat's window is read");
    assert_eq!(on[1]["window_on"], false, "off: no longer");
    person.panels.facts.desktop = false;
    person.panels.set(Pick::Translate(TranslatePick::On(true)), &snap);
    let last = heard.patches.lock().unwrap().last().cloned().unwrap();
    assert!(last["translate"].get("window_on").is_none(), "in a headset: the desktop's own is not turned on");
}

/// OVL2-17: a menu going away under a held press does nothing: the list press is not run later, the held booster level and
/// smoothing are not saved.
#[test]
fn a_menu_going_away_under_a_held_press_does_nothing() {
    let (mut person, heard) = Person::heard();
    let snap = person.snap.clone();
    let p = &mut person.panels;
    p.open = Some(Around::QuickMenu);
    p.drag = Some(super::Drag { from: Some(0.0), scroll: 0.0, action: Some(Action::DemoAvatar), moved: false, bar: false, speed: 0.0, last: None });
    p.booster_held = Some(orbiters_booster::Level::default());
    p.smoothing_held = Some((super::panels::Smoothed::QuickMenu, 40));
    p.set_open(None, Vec::new(), &snap);
    assert!(p.pressed_late.is_none(), "the press is not kept to be run later");
    assert!(p.booster_held.is_none() && p.smoothing_held.is_none() && p.drag.is_none());
    assert!(heard.boosters.lock().unwrap().is_empty(), "no booster level saved: {:?}", heard.boosters.lock().unwrap());
    assert!(heard.patches.lock().unwrap().is_empty(), "nothing saved: {:?}", heard.patches.lock().unwrap());
    // A real let-go still does what it did.
    p.drag = Some(super::Drag { from: Some(0.0), scroll: 0.0, action: Some(Action::DemoAvatar), moved: false, bar: false, speed: 0.0, last: None });
    p.release();
    assert!(p.pressed_late.is_some(), "a let-go runs the press, as before");
}

/// Batch 1233: a menu closed over a 3D picture lets go of it at once, as no turn follows with no menu up; its thread is told to stop,
/// even while it still loads.
#[test]
fn a_menu_closed_over_a_3d_picture_lets_go_of_it() {
    let (mut person, _) = Person::heard();
    let snap = person.snap.clone();
    let p = &mut person.panels;
    p.open = Some(Around::QuickMenu);
    p.facts.sheet = Some(super::Sheet::Pictures);
    p.facts.opened = Some(0);
    let (gone, went) = std::sync::mpsc::channel::<()>();
    p.sheet_view = Some(super::sheet_view::SheetView::open_with(
        move || {
            let _held = gone;
            anyhow::bail!("no capture in a test")
        },
        false,
        0,
    ));
    p.set_open(None, Vec::new(), &snap);
    assert!(p.sheet_view.is_none(), "the capture went with the menu");
    assert_eq!(went.recv_timeout(std::time::Duration::from_secs(20)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected), "and what it was loading");
}

/// verify-vr on OVL2-17: a tap let go on a list row earns its action; the menu closing before the next turn does not erase it, and
/// it runs exactly once.
#[test]
fn an_action_earned_by_a_let_go_runs_once_though_the_menu_closed() {
    let (mut person, heard) = Person::heard();
    let snap = person.snap.clone();
    let p = &mut person.panels;
    p.open = Some(Around::QuickMenu);
    p.drag = Some(super::Drag { from: Some(0.0), scroll: 0.0, action: Some(Action::NewConversation), moved: false, bar: false, speed: 0.0, last: None });
    p.release();
    p.set_open(None, Vec::new(), &snap);
    p.run_pending(&snap);
    p.run_pending(&snap);
    let runs = heard.said().iter().filter(|c| c.contains("NewConversation")).count();
    assert_eq!(runs, 1, "{:?}", heard.said());
}

/// verify2: two rows let go before the turn that runs them (two clicks between two reads on the desktop, or the other hand's) are
/// two actions, each once.
#[test]
fn two_let_goes_before_a_turn_are_two_actions() {
    let (mut person, heard) = Person::heard();
    let snap = person.snap.clone();
    let p = &mut person.panels;
    p.open = Some(Around::QuickMenu);
    for _ in 0..2 {
        p.drag = Some(super::Drag { from: Some(0.0), scroll: 0.0, action: Some(Action::NewConversation), moved: false, bar: false, speed: 0.0, last: None });
        p.release();
    }
    p.run_pending(&snap);
    p.run_pending(&snap);
    let runs = heard.said().iter().filter(|c| c.contains("NewConversation")).count();
    assert_eq!(runs, 2, "{:?}", heard.said());
}

/// Enzo, batch 1205: Public Avatars' pictures showed at once in the window and slowly, or never, in the headset's menu. Pictures the window
/// already keeps on this computer (its avatars' picture folder) are on the overlay's page within a few turns of its opening, the list's and
/// the picked avatar's alike, whether the page is painted on the overlay's own thread (the desktop's) or by its page worker (the headset's),
/// and it is measured: how many turns and how long until every tile in view has its picture.
#[test]
fn public_avatars_kept_pictures_show_in_the_headset_as_in_the_window() {
    for worker in [true, false] {
        let (turns, took) = public_avatars_pictures_shown(worker);
        println!("public avatars, {}: every kept picture shown after {turns} turns, {took:?}", if worker { "page worker (headset)" } else { "on the overlay's thread (desktop)" });
        assert!(turns <= 30, "{turns} turns of the overlay's loop for pictures kept on this computer (page worker {worker})");
    }
}

/// Turns, and the time, until every Public Avatars tile in view and the picked avatar have their kept pictures on the painted page.
fn public_avatars_pictures_shown(worker: bool) -> (usize, Duration) {
    use crate::public_avatars::{Kind, Load, Section, Staged};
    use crate::worlds::{Look as Slot, Picture};
    let mut person = Person::new();
    person.panels.stage.async_pages = worker;
    let png = {
        let img = image::RgbaImage::from_fn(256, 192, |x, y| image::Rgba([(x % 200) as u8, (y % 180) as u8, 90, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let mut avatars = crate::public_avatars::sample(&["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L"], 500);
    for a in &mut avatars {
        a.thumbnail = format!("https://api.vrchat.cloud/api/1/image/file_{}/1/256", &a.id[5..]);
        let file = crate::worlds::avatar_file_for_test(&a.id, &a.thumbnail);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &png).unwrap();
    }
    let first = avatars[0].id.clone();
    let featured = Section { kind: Kind::Featured, avatars, load: Load::Ready { more: false }, note: None };
    person.panels.avatars.stand_in(Staged { featured: Some(featured), selected: Some((first, crate::public_avatars::Checked::Unknown)), ..Staged::default() });
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns(2);
    let began = Instant::now();
    person.press(Action::PublicAvatars);
    let mut turns = 0usize;
    // The tiles in view and the picked one: whether the page was painted with their pictures (the worker's last page), or, painted on the
    // overlay's thread, whether their pictures are textures the page drew.
    let state = |p: &Person| -> (usize, usize, bool, String) {
        let facts = super::panels::public_avatars_sheet::facts(&p.panels.avatars, &p.snap, false, p.panels.stage.host.menu.layout);
        let shown = super::panels::public_avatars_sheet::shown(&facts, p.panels.facts.gallery_scroll);
        let scope = facts.scope.clone().expect("a scope");
        let slot = |id: &str, url: &str| p.panels.avatar_pictures.as_ref().map_or(Slot::NotAsked, |s| s.look(&Picture::Avatar { scope: scope.clone(), avatar_id: id.into(), url: url.into() }));
        let ready = |id: &str, url: &str| matches!(slot(id, url), Slot::Ready(_));
        let painted = p.panels.stage.cache.iter().rev().find(|f| f.sheet == Sheet::PublicAvatars).map(|f| f.facts.public_avatars.clone());
        let (with, picked) = match (&painted, worker) {
            (Some(f), true) => (shown.iter().filter(|i| f.tiles.get(**i).is_some_and(|t| t.picture.is_some())).count(), f.selected.as_ref().is_some_and(|s| s.2.is_some())),
            (None, true) => (0, false),
            (_, false) => (
                shown.iter().filter(|i| facts.tiles.get(**i).is_some_and(|t| ready(&t.avatar.id, &t.avatar.thumbnail))).count(),
                facts.selected.as_ref().is_some_and(|(a, _, _)| ready(&a.id, &a.thumbnail)),
            ),
        };
        let slots: Vec<String> = shown.iter().filter_map(|i| facts.tiles.get(*i)).map(|t| match slot(&t.avatar.id, &t.avatar.thumbnail) { Slot::NotAsked => "-", Slot::Loading => "L", Slot::Ready(_) => "R", Slot::Missing => "M" }.to_string()).collect();
        (shown.len(), with, picked, format!("slots {}, painted pages {:?}", slots.join(""), p.panels.stage.cache.iter().map(|f| f.sheet).collect::<Vec<_>>()))
    };
    loop {
        let (shown, with, picked, how) = state(&person);
        if shown > 0 && with == shown && picked {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "page worker {worker}: after {turns} turns ({:?}): {with} of {shown} tiles with their pictures, the picked one's {picked}; open {:?}; {how}",
            began.elapsed(),
            person.panels.facts.sheet,
        );
        std::thread::sleep(Duration::from_millis(11));
        person.turn();
        turns += 1;
    }
    (turns, began.elapsed())
}

impl Person {
    fn new() -> Self {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let panels = Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        let snap = Arc::new(crate::screenshot::idle_snapshot(&Settings::default(), &[]));
        Self { panels, snap, around: None, library: 0, _alone: alone, at: None, sheet_size: 1.0 }
    }

    /// From now on this person's turns keep a time of their own, each [`CLOCKED_TURN`] after the last, its springs moved as far, and what waits on time in a
    /// turn (a gesture whose end never came, a list's spring home, the speed a list is thrown at) is judged on it, the same whatever else the machine is doing:
    /// on wall time, a stretch test's turns slowed past its second under the release gate's load, even run alone, and failed it four times in two days.
    fn on_a_clock(&mut self) {
        self.at = Some(Instant::now());
        self.panels.turn_at = self.at;
    }

    /// Now: on this person's own clock when they keep one.
    fn now(&self) -> Instant {
        self.at.unwrap_or_else(Instant::now)
    }

    /// A person whose presses reach a backend that keeps what it was asked: N4N0's commands and sign-ins.
    fn heard() -> (Self, Arc<Heard>) {
        let mut person = Self::new();
        let heard = Arc::new(Heard::default());
        person.panels = Panels::new(heard.clone(), 2.0, true);
        (person, heard)
    }

    /// One turn of the overlay's loop, as `vr.rs` takes it; on this person's own clock, a [`CLOCKED_TURN`] after the last, when they keep one.
    fn turn(&mut self) {
        let Some(at) = self.at.as_mut() else {
            turn_sized(&mut self.panels, &self.snap, self.around, self.library, 0.011, self.sheet_size);
            return;
        };
        *at += CLOCKED_TURN;
        let at = *at;
        self.panels.turn_at = Some(at);
        if let Some(worlds) = self.panels.stage.worlds.as_mut() {
            worlds.clock_for_test(at);
        }
        turn_sized(&mut self.panels, &self.snap, self.around, self.library, CLOCKED_TURN.as_secs_f32(), self.sheet_size);
    }

    /// A person whose computer plays the menus' sample song, with its picture, whatever this computer plays: for what compares pictures.
    fn with_a_song() -> Self {
        let mut person = Self::new();
        hears_a_song(&mut person.panels);
        person
    }

    /// Turns until `done`, for what another thread brings (the gallery's list): it comes in its own time.
    fn turns_until(&mut self, what: &str, done: impl Fn(&Person) -> bool) {
        let began = Instant::now();
        while !done(self) {
            // Against a hang only, as everything another thread brings here ([`AT_REST_HANG`]): a 10 s clock ran out under load (batch 1214 y9).
            assert!(began.elapsed() < AT_REST_HANG, "{what}: it never came");
            std::thread::sleep(Duration::from_millis(2));
            self.turn();
        }
    }

    /// Turns until every part is painted and at rest and the gallery's list is read. The two halves wait differently (BUILD-9): the springs move a fixed 11 ms a turn,
    /// so once the pictures and the list are in they must rest within [`AT_REST_TURNS`] turns whatever the machine does; the pictures and the list come from other
    /// threads, in their own time, so they have a clock, only against a hang: a debug build sharing the processor with other builds took more than 10 s for what
    /// takes about one alone. A failure says how many turns it took and what was still moving, unpainted or being read.
    fn turns_until_at_rest(&mut self, what: &str) {
        let began = Instant::now();
        let (mut turns, mut since_in) = (0usize, 0usize);
        loop {
            let moving: Vec<Zone> = self.panels.all().filter(|p| !p.appear.settled()).map(|p| p.zone).collect();
            let unpainted: Vec<Zone> = self.panels.all().filter(|p| !p.painted).map(|p| p.zone).collect();
            // The list is taken only on a sheet that shows it (Photos & captures, All tools): one still being read when another sheet was pressed waits there for
            // the gallery's next showing, and is not what a part at rest waits for. On a loaded machine the list thread answered after the press, and the test
            // waited its whole clock for it.
            let reading = self.panels.recents.rx.is_some() && matches!(self.panels.facts.sheet, Some(Sheet::Pictures | Sheet::All));
            if moving.is_empty() && unpainted.is_empty() && !reading {
                return;
            }
            since_in = if unpainted.is_empty() && !reading { since_in + 1 } else { 0 };
            let state = || format!("after {turns} turns ({:?}): moving {moving:?}, unpainted {unpainted:?}, the list being read {reading}, the painter busy {}", began.elapsed(), self.panels.stage.painter.busy());
            assert!(since_in <= AT_REST_TURNS, "{what}: the springs never rested, {}", state());
            assert!(began.elapsed() < AT_REST_HANG, "{what}: the pictures or the list never came, {}", state());
            std::thread::sleep(Duration::from_millis(2));
            self.turn();
            turns += 1;
        }
    }

    fn turns(&mut self, n: usize) {
        for _ in 0..n {
            self.turn();
        }
    }

    /// Where something that does `action` is: its part's place in the list, and a point on it.
    fn find(&self, action: Action) -> Option<(usize, egui::Pos2)> {
        find_on(&self.panels, action)
    }

    /// Points at `target` on the 3D worlds sheet's page, presses and lets go, a turn each, the page told each turn that it is on a sheet in VR (`relay`), as
    /// `vr.rs` tells it; the hand then goes.
    fn press_world(&mut self, target: crate::overlay::worlds::panel::Target, relay: &crate::overlay::worlds::panel::Status) {
        // A docked view animates continuously, so the painter need never be idle. Wait for the
        // requested target in the published picture, just as a person presses what is visible.
        if self.panels.stage.async_pages { self.turns_until("the displayed worlds page", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted) && p.panels.stage.worlds.as_ref().is_some_and(|w| w.target_for_test(target).is_some())); }
        let at = self.panels.stage.worlds.as_ref().and_then(|w| w.target_for_test(target)).unwrap_or_else(|| panic!("nothing is {target:?} on the page"));
        let sheet = self.panels.all().count() - 1;
        let snap = self.snap.clone();
        let step = |person: &mut Person| {
            let _ = person.panels.world_relay(relay.clone());
            person.turn();
        };
        self.panels.hover(Some((sheet, at)));
        step(self);
        self.panels.press(&snap);
        step(self);
        self.panels.release();
        step(self);
        self.panels.hover(None);
        step(self);
    }

    /// Points at what does `action`, presses and lets go, with turns between as a hand takes them.
    fn press(&mut self, action: Action) -> super::Pressed {
        // In a headset the wing's Ask N4N0 is Fast walk since batch 1201 C: Ask N4N0 is All tools' tile or the head's tab there, whose press is
        // this same one (the press a test meant from the wing); its switch is reached on All tools, as a person does.
        if action == Action::Talk && self.find(action).is_none() {
            let mut out = super::Pressed::default();
            let snap = self.snap.clone();
            self.panels.act(action, &snap, &mut out);
            self.turn();
            return out;
        }
        // Out of All tools with Ask N4N0's tile (Enzo, 2026-12-02): the switch is on N4N0's conversation in Social, which All tools' live tile opens.
        if action == Action::AssistantSwitch && self.find(action).is_none() && self.find(Action::All).is_some() {
            self.press(Action::All);
            self.turns(2);
            self.press(Action::Social);
            self.turns(2);
        }
        if self.panels.stage.async_pages { self.turns_until("the displayed control", |p| p.find(action).is_some()); }
        let (part, at) = self.find(action).unwrap_or_else(|| panic!("nothing does {action:?}"));
        self.panels.hover(Some((part, at)));
        self.turn();
        let pressed = self.panels.press(&self.snap);
        self.turn();
        self.panels.release();
        self.turn();
        pressed
    }
}

#[test]
fn tracking_thumbs_use_configured_values_while_the_driver_view_lags() {
    let mut person = Person::new();
    let mut snap = (*person.snap).clone();
    snap.settings.tracking.enabled = true;
    snap.settings.tracking.ms = [90, 70, 40];
    snap.n4n0.tracking = Some(orbiters_n4n0::status::TrackingView { on: false, ms: [0, 0, 0], note: String::new() });
    person.snap = Arc::new(snap);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert_eq!(person.panels.facts.tracking.as_ref().map(|t| (t.0, t.1)), Some((true, [90, 70, 40])));
}

/// Enzo: "When I click the saved looks tile, it makes the whole menu bug and become unresponsive": with real saved looks on the list, in both looks, everything on the page pressed.
#[test]
fn saved_looks_with_real_looks_answers() {
    use crate::ipc::N4n0Command;
    use orbiters_core::settings::MenuLook;
    use orbiters_n4n0::status::{StateView, StatesView};
    for look in [MenuLook::Modern, MenuLook::Retro] {
        let (mut person, heard) = Person::heard();
        let mut snap = (*person.snap).clone();
        snap.settings.orbit.theme = look;
        snap.n4n0.states = StatesView {
            avatar_id: Some("avtr_x".into()),
            avatar_name: Some("Ghost".into()),
            states: (0..9).map(|i| StateView { id: format!("s{i}"), name: format!("Look {i} ちま é 🌸 a very long name that goes on and on and on and on"), default: i == 0, saved_utc: "2026-11-07T10:00:00Z".into(), pose: false, size: false, parameters: 12, pose_parameters: 0, eye_height: Some(1.4) }).collect(),
            note: None,
            saving: false,
            avatars: vec![],
            locomotion: None,
            pose_carry: None,
        };
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::All);
        person.turns(3);
        let began = Instant::now();
        person.press(Action::Page(Target::States));
        person.turns(3);
        println!("saved looks {look:?}: open in {:?}", began.elapsed());
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
        assert_eq!(person.panels.stage.host.menu.page, orbiters_n4n0_core::menu::Page::States);
        // At rest it paints nothing, or nothing else would get a turn. At rest is once the press's pop is over: it runs on the clock for `POP` (700 ms), and 43 turns
        // took less than that on a fast run, which then still painted it (dev.21's test run failed here once).
        let waited = Instant::now();
        while person.panels.stage.host.menu.popping().is_some() {
            assert!(waited.elapsed() < orbiters_n4n0_core::menu::POP * 3, "{look:?}: the pop never ends");
            std::thread::sleep(Duration::from_millis(5));
        }
        // What runs on the clock (a part coming in, a fade) ends in its own time, not in a number of turns: under load 40 turns ran before it had, and painted
        // (dev.29's test run failed here). Turned until three turns in a row paint nothing, with a deadline far past any of them; a part that never comes to rest
        // still fails here.
        let quiet_turn = |person: &mut Person| {
            let mut painted = 0;
            person.panels.follow(&person.snap, 0);
            person.panels.menu_turn(&person.snap);
            person.panels.step_springs(0.011);
            person.panels.paint(&person.snap, |_, _| painted += 1);
            painted == 0
        };
        let settling = Instant::now();
        let mut quiet = 0;
        while quiet < 3 {
            quiet = if quiet_turn(&mut person) { quiet + 1 } else { 0 };
            assert!(settling.elapsed() < Duration::from_secs(10), "{look:?}: it never comes to rest");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut painted = 0;
        for _ in 0..10 {
            person.panels.follow(&person.snap, 0);
            person.panels.menu_turn(&person.snap);
            person.panels.step_springs(0.011);
            person.panels.paint(&person.snap, |_, _| painted += 1);
        }
        assert_eq!(painted, 0, "{look:?}: at rest");
        // Every point answers.
        let part = person.panels.list.len();
        let mut found = 0;
        let began = Instant::now();
        for y in (40..560).step_by(20) {
            person.panels.hover(Some((part, egui::pos2(500.0, y as f32))));
            person.turn();
            found += person.panels.takeover.as_ref().is_some_and(|p| p.hover.is_some()) as usize;
        }
        println!("saved looks {look:?}: {found} of 26 points on a row, 26 turns in {:?}", began.elapsed());
        assert!(found > 5);
        // A trash press takes no other row action. Changing row or waiting out
        // the confirmation starts again. Only the matching second press deletes.
        let trash = |person: &mut Person, row: usize| {
            person.panels.hover(Some((part, egui::pos2(780.0, 223.0 + row as f32 * 76.0))));
            person.turn();
            let hit = person.panels.takeover.as_ref().and_then(|p| p.hover).unwrap();
            assert_eq!(super::panels::states_sheet::delete_index(hit), Some(row));
            assert!(person.panels.press(&person.snap).clicked);
            person.panels.release();
            person.turns(2);
        };
        let actions = || heard.n4n0.lock().unwrap().iter().filter(|c| matches!(c, N4n0Command::States { .. })).count();
        let before = actions();
        trash(&mut person, 0);
        trash(&mut person, 1);
        person.panels.deleting_state.as_mut().unwrap().2 -= super::ARM_FOR;
        trash(&mut person, 1);
        assert_eq!(actions(), before);
        assert_eq!(person.panels.facts.deleting_state.as_deref(), Some("s1"));
        trash(&mut person, 1);
        assert_eq!(actions(), before + 1);
        assert!(heard.n4n0.lock().unwrap().iter().any(|c| matches!(c, N4n0Command::States {
            action: crate::state::StateAction::Delete { id }, avatar: Some(avatar)
        } if id == "s1" && avatar == "avtr_x")));
        assert!(person.panels.deleting_state.is_none());
        // Its rows, its pages, and back to All tools; the wing around it answers all the while.
        let at = |x: f32, y: f32| (part, egui::pos2(x, y));
        for (what, point, target) in [
            ("a row", at(300.0, 223.0), Target::StateApply(0)),
            ("last visible row", at(300.0, 527.0), Target::StateApply(4)),
            ("next", at(964.0, 52.0), Target::Next),
            ("previous", at(836.0, 52.0), Target::Previous),
            ("apply", at(898.0, 223.0), Target::StateApply(0)),
            ("default", at(730.0, 223.0), Target::StateMark(0)),
        ] {
            person.panels.hover(Some(point));
            person.turn();
            let hit = person.panels.takeover.as_ref().and_then(|p| p.hover).expect("a control at this point");
            assert_eq!(super::panels::states_sheet::hit_target(&person.panels.stage.host.menu, hit), Some(target), "{what}");
            let clicked = person.panels.press(&person.snap).clicked;
            person.panels.release();
            person.turns(3);
            assert!(clicked, "{what}");
            assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu), "{what}: it stays");
        }
        assert!(person.find(Action::Pictures).is_some(), "the head's tabs are there");
        assert!(person.press(Action::Back).clicked, "back");
        person.turns(3);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "back to All tools");
        person.press(Action::Page(Target::States));
        person.turns(3);
        assert_eq!(person.panels.stage.host.menu.page, orbiters_n4n0_core::menu::Page::States, "and in again");
    }
}

/// One turn of the overlay's loop on `panels`, as `vr.rs` takes it. Gives what was handed to the platform: each part and how much of its picture.
fn turn_of(panels: &mut Panels, snap: &Snapshot, around: Option<Around>, library: u64) -> Vec<(Zone, [u32; 2], [u32; 4])> {
    turn_by(panels, snap, around, library, 0.011)
}

/// Turns `panels` until nothing in them waits or moves: the gallery's list read, the page worker idle, every part painted and
/// settled, the gallery's scroll home and not thrown; then as many turns again for both of two compared, 30 in a row so.
/// What comes from other threads has a clock against a hang only ([`AT_REST_HANG`]); the springs move a fixed 11 ms a turn.
fn panels_at_rest(panels: &mut Panels, snap: &Snapshot, around: Option<Around>, what: &str) {
    let began = Instant::now();
    let (mut turns, mut quiet) = (0usize, 0usize);
    while quiet < 30 {
        turn_of(panels, snap, around, 0);
        turns += 1;
        let still = panels.recents.rx.is_none()
            && !panels.stage.painter.busy()
            && panels.all().all(|p| p.painted && p.appear.settled())
            && (panels.facts.gallery_scroll - panels.gallery_to).abs() < 0.01
            && panels.throw == 0.0;
        quiet = if still { quiet + 1 } else { 0 };
        assert!(began.elapsed() < AT_REST_HANG, "{what}: never at rest after {turns} turns ({:?})", began.elapsed());
        if !still {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// [`turn_of`], its springs moved `dt` seconds on.
fn turn_by(panels: &mut Panels, snap: &Snapshot, around: Option<Around>, library: u64, dt: f32) -> Vec<(Zone, [u32; 2], [u32; 4])> {
    turn_sized(panels, snap, around, library, dt, 1.0)
}

/// A sheet's page or head (`Zone::Takeover`, `Zone::SheetBack`) at `size` times its size, about the page's foot's middle as `vr::sheet_place_at` makes them.
fn sized(zone: Zone, size: f32) -> Placed {
    let mut placed = zones::in_units(zone);
    if size != 1.0 {
        let anchor = zones::in_units(Zone::Takeover).rect.center_bottom();
        placed.rect = egui::Rect::from_min_max(anchor + (placed.rect.min - anchor) * size, anchor + (placed.rect.max - anchor) * size);
    }
    placed
}

/// [`turn_by`] with the sheet at `size` times its size ([`sized`]).
fn turn_sized(panels: &mut Panels, snap: &Snapshot, around: Option<Around>, library: u64, dt: f32, size: f32) -> Vec<(Zone, [u32; 2], [u32; 4])> {
    let mut places: Vec<Placed> = around.map_or_else(Vec::new, |m| Zone::around(m).iter().map(|z| zones::in_units(*z)).collect());
    panels.way_back(around, &mut places);
    panels.takeover_place = Some(sized(Zone::Takeover, size));
    panels.back_place = Some(sized(Zone::SheetBack, size));
    panels.set_open(around, places, snap);
    panels.serve_menu(snap);
    panels.follow(snap, library);
    panels.serve_assistant(snap);
    panels.serve_avatar_gun(snap);
    panels.menu_turn(snap);
    panels.step_springs(dt);
    let mut handed = Vec::new();
    panels.paint(snap, |panel, changed| handed.push((panel.zone, panel.px, changed)));
    handed
}

/// Has `panels` hear the menus' sample song with its picture, from a watcher of its own that reads nothing of this computer.
fn hears_a_song(panels: &mut Panels) {
    use crate::overlay::menu_pages::{sample_art, sample_media, SAMPLE_ART};
    let media = Arc::new(crate::media::Watcher::new(|| Box::new(orbiters_n4n0::media::NoMedia)));
    media.stand_in(crate::media::Reading {
        media: Some(sample_media()),
        volume: Some(orbiters_n4n0_core::menu::Volume { percent: 40, muted: false }),
        art: Some(Arc::new(crate::media::Art { key: SAMPLE_ART.into(), rgb: sample_art() })),
    });
    panels.stage = super::Stage::new([1, 1], false, &media);
    panels.media = media;
}

/// All of every part that a person can see and a pointer can reach, a line a part: where it is, whether it shows and how far in, what is pointed at and pressed on it, what
/// can be pressed on it, and its picture once it has one.
fn seen(panels: &Panels) -> Vec<String> {
    use std::hash::{Hash, Hasher};
    panels
        .all()
        .map(|p| {
            let mut picture = std::collections::hash_map::DefaultHasher::new();
            if p.painted {
                p.pixels().hash(&mut picture);
            }
            format!(
                "{:?} at {:?}, shown {}, painted {}, alpha {}, out {}, hover {:?}, pressed {:?}, items {:?}, picture {:x}", // i18n: not shown (test state comparison diagnostic)
                p.zone,
                p.placed,
                p.shown,
                p.painted,
                p.appear.alpha(),
                p.outward(),
                p.hover,
                p.pressed,
                p.items,
                picture.finish()
            )
        })
        .collect()
}

/// The architecture review's DRT-23: the parts of a menu that closed are kept for its next opening, each with its interface, its fonts and what it painted last. Whatever the
/// first opening was left in, the next one must be a first opening to the eye and to the pointer: here a menu is left with a sheet open and scrolled, a tile pointed at and
/// pressed and never let go, and closed under the hand; then opened again beside menus made that moment, and compared with them turn by turn: every part's place, whether it
/// shows, how far in it is, what is pointed at, pressed and pressable on it, and every pixel of its picture. In both looks, around both menus, and with the look changed
/// while it was closed.
#[test]
fn a_menu_opened_again_is_one_opened_for_the_first_time() {
    use orbiters_core::settings::MenuLook;
    for (look, look_after, around) in [
        (MenuLook::Modern, MenuLook::Modern, Around::QuickMenu),
        (MenuLook::Modern, MenuLook::Modern, Around::Wheel),
        (MenuLook::Retro, MenuLook::Retro, Around::QuickMenu),
        (MenuLook::Retro, MenuLook::Retro, Around::Wheel),
        (MenuLook::Modern, MenuLook::Retro, Around::QuickMenu),
        (MenuLook::Retro, MenuLook::Modern, Around::Wheel),
    ] {
        let case = format!("{look:?} then {look_after:?}, {around:?}");
        let mut person = Person::with_a_song();
        // No list of this computer's pictures on the sheet.
        fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
            Vec::new()
        }
        person.panels.recents.lister = Some(none);
        let mut snap = (*person.snap).clone();
        snap.settings.orbit.theme = look;
        person.snap = Arc::new(snap);
        person.around = Some(around);
        person.turns(40);
        assert!(person.panels.all().all(|p| p.painted), "{case}: the first opening");
        // A sheet, scrolled; then something pointed at, pressed, and held.
        person.press(Action::All);
        person.turns(4);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "{case}");
        person.panels.wheel(-2.0);
        person.turns(4);
        let held = person.find(Action::Pictures).or_else(|| person.find(Action::Back)).expect("something to hold");
        person.panels.hover(Some(held));
        person.turn();
        person.panels.press(&person.snap.clone());
        person.turn();
        assert!(person.panels.all().any(|p| p.pressed.is_some() || p.hover.is_some()), "{case}: held");
        // Closed under the hand.
        person.around = None;
        person.turns(3);
        assert!(person.panels.is_empty(), "{case}");
        let (kept, bytes) = person.panels.resting();
        assert!(kept >= Zone::around(around).len(), "{case}: {kept} parts kept");
        assert!(bytes <= super::RESTS_HOLD, "{case}: {bytes} bytes kept");
        // The look may change while it is closed (from the app's window, say).
        let mut snap = (*person.snap).clone();
        snap.settings.orbit.theme = look_after;
        person.snap = Arc::new(snap);
        // Opened again, beside one made now.
        let mut fresh = Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        hears_a_song(&mut fresh);
        fresh.recents.lister = Some(none);
        for n in 0..120 {
            let time = 500.0 + n as f64 * 0.011;
            (person.panels.clock, fresh.clock) = (Some(time), Some(time));
            let again = turn_of(&mut person.panels, &person.snap, Some(around), 0);
            let first = turn_of(&mut fresh, &person.snap, Some(around), 0);
            assert_eq!(person.panels.facts.sheet, None, "{case}, turn {n}: the sheet does not come back");
            assert!(person.panels.takeover.is_none(), "{case}, turn {n}");
            if n == 0 {
                // What the platform holds of a part is replaced whole at every opening, as it was when each opening made its parts.
                assert_eq!(again.len(), person.panels.list.len(), "{case}: every part is handed over at once");
                assert!(again.iter().all(|(_, px, changed)| *changed == [0, 0, px[0], px[1]]), "{case}: and whole: {again:?}");
                assert_eq!(again.iter().map(|h| h.0).collect::<Vec<_>>(), first.iter().map(|h| h.0).collect::<Vec<_>>(), "{case}");
            }
            // From the first turn: a part made that moment has its whole picture at its first paint (the paint bench's log shows no part whose second differs).
            assert_eq!(seen(&person.panels), seen(&fresh), "{case}, turn {n}");
        }
        assert!(person.panels.all().all(|p| p.painted && p.appear.settled()), "{case}: and it came to rest");
    }
}

/// Where something that does `action` is on `panels`: its part's place in the list, and a point on it.
fn find_on(panels: &Panels, action: Action) -> Option<(usize, egui::Pos2)> {
    panels.all().enumerate().find_map(|(i, p)| p.items.iter().find(|item: &&Item| item.action == action).map(|item| (i, item.rect.center())))
}

/// Points at what does `action` on `panels`, presses and lets go, a turn each; the hand then goes.
fn press_on(panels: &mut Panels, snap: &Snapshot, around: Option<Around>, action: Action) {
    let at = find_on(panels, action).unwrap_or_else(|| panic!("nothing does {action:?}"));
    panels.hover(Some(at));
    turn_of(panels, snap, around, 0);
    panels.press(snap);
    turn_of(panels, snap, around, 0);
    panels.release();
    turn_of(panels, snap, around, 0);
    panels.hover(None);
    turn_of(panels, snap, around, 0);
}

/// What keeping a part's interface costs in exactness, and what [`Panels::fonts_anew`] buys. A part's letters are drawn from an atlas that fills as the part draws words,
/// so where a letter lies in it depends on what the part said before; the edge of a letter drawn from another place can come out a level or two of 255 apart. Here the
/// sheet's head and the caption say many things around the Quick Menu, and are then used again from the wheel, beside parts made that moment: with the interface kept, no
/// pixel of any part is more than a few levels from the new part's, and few are off at all; with it made anew, none is.
#[test]
fn a_kept_part_is_a_level_or_two_off_a_new_one_at_most_and_not_at_all_with_its_interface_anew() {
    // This sample corpus has an English atlas-history bound. Do not let an earlier
    // controller test or the computer's locale select a different corpus halfway
    // through its retained/fresh comparison. Pixel assertions remain unchanged.
    orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
    fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        Vec::new()
    }
    for anew in [false, true] {
        let mut person = Person::with_a_song();
        Arc::make_mut(&mut person.snap).settings.language = Some("en".into());
        person.panels.recents.lister = Some(none);
        person.panels.fonts_anew = anew;
        person.panels.clock = Some(1.0);
        // One instant for every turn of both: what waits on time in a turn waits the same for the kept part and the new one.
        let instant = Instant::now();
        person.panels.turn_at = Some(instant);
        let snap = person.snap.clone();
        // Around the Quick Menu: sheets, and everything beside it pointed at, so that the head and the caption say what each does.
        let quick_menu = Some(Around::QuickMenu);
        for _ in 0..40 {
            turn_of(&mut person.panels, &snap, quick_menu, 0);
        }
        for sheet in [Action::All, Action::Pictures, Action::Page(Target::Instances), Action::All, Action::Settings] {
            press_on(&mut person.panels, &snap, quick_menu, sheet);
            for action in [Action::Worlds, Action::Pictures, Action::Talk, Action::All, Action::PlayPause] {
                if let Some(at) = find_on(&person.panels, action) {
                    person.panels.hover(Some(at));
                    turn_of(&mut person.panels, &snap, quick_menu, 0);
                    turn_of(&mut person.panels, &snap, quick_menu, 0);
                }
            }
            person.panels.hover(None);
            for _ in 0..4 {
                turn_of(&mut person.panels, &snap, quick_menu, 0);
            }
        }
        for _ in 0..3 {
            turn_of(&mut person.panels, &snap, None, 0);
        }
        // From the wheel, beside menus made now.
        let mut fresh = Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        hears_a_song(&mut fresh);
        fresh.recents.lister = Some(none);
        fresh.clock = Some(1.0);
        fresh.turn_at = Some(instant);
        let wheel = Some(Around::Wheel);
        for panels in [&mut person.panels, &mut fresh] {
            for _ in 0..100 {
                turn_of(panels, &snap, wheel, 0);
            }
            press_on(panels, &snap, wheel, Action::All);
            for _ in 0..6 {
                turn_of(panels, &snap, wheel, 0);
            }
            press_on(panels, &snap, wheel, Action::Pictures);
            // Both at rest before they are compared: the list read, the page worker idle, every part painted and settled, the
            // gallery's scroll home (batch 1214: "50 ms" of the clock, then "30 turns after the list came", left one of them
            // with the page worker's pictures still coming on a loaded machine, 18 of 255 apart).
            panels_at_rest(panels, &snap, wheel, "the pictures sheet");
        }
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
        let (mut off, mut most, mut pixels) = (0usize, 0u8, 0usize);
        // Which parts are off, and where on them: what a failure is found by.
        let mut parts_off = Vec::new();
        for (kept, new) in person.panels.all().zip(fresh.all()) {
            assert_eq!((kept.zone, kept.px, kept.painted, kept.shown), (new.zone, new.px, new.painted, new.shown));
            let (mut here, mut within) = (0usize, [u32::MAX, u32::MAX, 0, 0]);
            for (i, (a, b)) in kept.pixels().iter().zip(new.pixels()).enumerate() {
                let apart = a.abs_diff(*b);
                off += (apart > 0) as usize;
                most = most.max(apart);
                if apart > 0 {
                    let (x, y) = ((i / 4) as u32 % kept.px[0], (i / 4) as u32 / kept.px[0]);
                    here += 1;
                    within = [within[0].min(x), within[1].min(y), within[2].max(x), within[3].max(y)];
                }
            }
            if here > 0 {
                parts_off.push(format!("{:?} ({} x {}): {here} bytes within {within:?}", kept.zone, kept.px[0], kept.px[1]));
            }
            pixels += kept.pixels().len();
        }
        println!("interface anew {anew}: {off} of {pixels} bytes of the pictures differ, by {most} of 255 at most: {parts_off:?}");
        if anew {
            assert_eq!((off, most), (0, 0), "made anew, every pixel is a new part's: {parts_off:?}");
        } else {
            assert!(most <= 3, "kept, a letter's edge is {most} of 255 off a new part's");
            assert!(off * 500 <= pixels, "and {off} of {pixels} bytes are off at all");
        }
    }
    });
}

/// With a menu up and nothing changing, no part is due a picture. Every part was, every turn: the facts held a new empty gallery each turn, and galleries are compared by
/// being the same list, so the facts "changed" ninety times a second and every part was laid out and compared again to change no pixel (the paint bench counted them; the
/// architecture review's DRT-26). Around both menus, and on sheets.
#[test]
fn with_nothing_changing_no_part_is_painted() {
    fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        Vec::new()
    }
    // One turn but for the painting: which parts are due a picture; then they are painted.
    fn due(person: &mut Person) -> Vec<Zone> {
        let mut places: Vec<Placed> = person.around.map_or_else(Vec::new, |m| Zone::around(m).iter().map(|z| zones::in_units(*z)).collect());
        person.panels.way_back(person.around, &mut places);
        person.panels.set_open(person.around, places, &person.snap);
        person.panels.follow(&person.snap, 0);
        person.panels.menu_turn(&person.snap);
        person.panels.step_springs(0.011);
        let due = person.panels.all().filter(|p| p.dirty).map(|p| p.zone).collect();
        person.panels.paint(&person.snap, |_, _| {});
        due
    }
    for (around, sheets) in [(Around::QuickMenu, &[][..]), (Around::QuickMenu, &[Action::All][..]), (Around::QuickMenu, &[Action::All, Action::Settings][..]), (Around::Wheel, &[][..]), (Around::Wheel, &[Action::All][..])] {
        let mut person = Person::with_a_song();
        person.panels.recents.lister = Some(none);
        person.around = Some(around);
        person.turns(3);
        for sheet in sheets {
            person.press(*sheet);
            person.turns(3);
        }
        // Everything in: the parts on their springs, the list read, the song's picture.
        person.turns_until_at_rest("its parts at rest");
        person.turns(10);
        for turn in 0..30 {
            assert_eq!(due(&mut person), [], "{around:?} {sheets:?}, turn {turn}: painted for nothing");
        }
        // And something that does change is still painted: the seconds to a 3D picture.
        let mut snap = (*person.snap).clone();
        snap.n4n0.photo_countdown = Some(3);
        person.snap = Arc::new(snap);
        assert!(!due(&mut person).is_empty(), "{around:?} {sheets:?}: a countdown");
    }
}

/// The flaky one above under load: All tools asks for the gallery's list, and Settings is pressed before the list thread answers (a
/// slow machine, here a list that waits). The list is taken only on a sheet that shows it, so the Settings sheet is at rest with it
/// pending; it was waited for until the clock ran out. The list is taken on the next showing of All tools.
#[test]
fn a_list_still_read_when_another_sheet_is_pressed_does_not_keep_the_menu_from_rest() {
    static LET_GO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn slow(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        let began = Instant::now();
        while !LET_GO.load(std::sync::atomic::Ordering::SeqCst) && began.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(2));
        }
        Vec::new()
    }
    LET_GO.store(false, std::sync::atomic::Ordering::SeqCst);
    let mut person = Person::with_a_song();
    person.panels.recents.lister = Some(slow);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    assert!(person.panels.recents.rx.is_some(), "All tools asked for the list");
    person.press(Action::Settings);
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Settings));
    let began = Instant::now();
    person.turns_until_at_rest("Settings, the list still being read");
    assert!(began.elapsed() < Duration::from_secs(60), "at rest without the list: {:?}", began.elapsed());
    assert!(person.panels.recents.rx.is_some(), "the list is still pending: nothing took it on Settings");
    LET_GO.store(true, std::sync::atomic::Ordering::SeqCst);
    person.panels.close_sheet();
    person.turns(3);
    person.press(Action::All);
    person.turns_until("the list taken on All tools", |p| p.panels.recents.rx.is_none());
}

/// What plays's picture arriving after its name (it is read apart, and can be large) is painted on All tools too. Only the parts around the menu were marked for it, and the
/// sheet's page had it because every part was painted every turn.
#[test]
fn the_song_s_picture_arriving_paints_all_tools_again() {
    use crate::overlay::menu_pages::{sample_art, sample_media};
    fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        Vec::new()
    }
    let mut person = Person::with_a_song();
    person.panels.recents.lister = Some(none);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns_until_at_rest("its parts at rest");
    person.turns(10);
    assert_eq!(turn_of(&mut person.panels, &person.snap, person.around, 0), [], "at rest");
    // The same song, with another picture for it.
    let mut media = sample_media();
    media.art = Some("art:another".into());
    let mut rgb = sample_art();
    rgb.pixels.iter_mut().for_each(|v| *v = 255 - *v);
    person.panels.media.stand_in(crate::media::Reading { media: Some(media), volume: Some(orbiters_n4n0_core::menu::Volume { percent: 40, muted: false }), art: Some(Arc::new(crate::media::Art { key: "art:another".into(), rgb })) });
    let mut handed = Vec::new();
    for _ in 0..20 {
        handed.extend(turn_of(&mut person.panels, &person.snap, person.around, 0).into_iter().map(|h| h.0));
    }
    // The wing is away while a sheet is up (Enzo, 2026-11-11): All tools has what plays.
    assert!(handed.contains(&Zone::Takeover), "All tools: {handed:?}");
}

/// The parts kept are bounded: one for a zone, those in use not among them, a part of another size made anew in its zone's place, all of them let go after
/// [`super::RESTS_FOR`] ([`super::RESTS_FOR_BEST`] with Best look), and the ones kept longest first when they hold too much.
#[test]
fn the_parts_kept_are_one_a_zone_and_are_let_go() {
    let mut person = Person::with_a_song();
    let now = Instant::now();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert_eq!(person.panels.resting().0, 0, "nothing closed yet");
    person.around = None;
    person.turns(2);
    // Its Stop is there only while a recording runs; Quit everything always in a headset (batch 1214), never on a screen.
    let quick_menu = Zone::around(Around::QuickMenu).iter().filter(|z| !z.only_while_needed() || person.panels.needed(**z)).count();
    assert_eq!(person.panels.resting().0, quick_menu);
    // Opened and closed again: the same ones, not more.
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert_eq!(person.panels.resting().0, 0, "they are the menu's again");
    assert!(person.panels.list.iter().all(|p| !p.again && p.painted), "and painted for this opening");
    person.around = None;
    person.turns(2);
    assert_eq!(person.panels.resting().0, quick_menu);
    // The wheel's are other zones.
    person.around = Some(Around::Wheel);
    person.turns(3);
    person.around = None;
    person.turns(2);
    let both = quick_menu + Zone::around(Around::Wheel).iter().filter(|z| !z.only_while_needed() || person.panels.needed(**z)).count();
    assert_eq!(person.panels.resting().0, both);
    // A part asked for at another size (the game's window resized on a desktop) is made anew, and the one kept for its zone goes.
    let mut larger = zones::in_units(Zone::WingWorlds);
    larger.rect = egui::Rect::from_min_size(larger.rect.min, larger.rect.size() * 1.5);
    let part = person.panels.part(larger, 0, false);
    assert!(!part.again, "a new part");
    assert_eq!(person.panels.resting().0, both - 1);
    person.panels.rest(part);
    assert_eq!(person.panels.resting().0, both, "one for its zone");
    // The same size again: that one.
    let part = person.panels.part(larger, 0, false);
    assert!(part.again);
    person.panels.rest(part);
    // Too much held: the ones kept longest go first.
    let (_, bytes) = person.panels.resting();
    let newest = person.panels.rested.last().map(|r| r.panel.zone);
    person.panels.hold_at_most(bytes / 2);
    let (kept, held) = person.panels.resting();
    assert!(kept < both && held <= bytes / 2, "{kept} parts, {held} of {bytes} bytes");
    assert_eq!(person.panels.rested.last().map(|r| r.panel.zone), newest, "the newest stays");
    // And after a while with no opening, all of them.
    person.panels.let_go(now + super::RESTS_FOR / 2);
    assert_eq!(person.panels.resting().0, kept, "not yet");
    // Best look keeps them longer (it spends memory on looks).
    super::ground::set_best(true);
    person.panels.let_go(Instant::now() + super::RESTS_FOR + Duration::from_secs(1));
    assert_eq!(person.panels.resting().0, kept, "kept longer with Best look");
    super::ground::set_best(false);
    person.panels.let_go(Instant::now() + super::RESTS_FOR + Duration::from_secs(1));
    assert_eq!(person.panels.resting(), (0, 0));
    assert_eq!(person.panels.held_bytes().iter().filter(|h| h.0 != "page textures").map(|h| h.1).sum::<u64>(), 0, "nothing else of the menus either");
    // An opening after that is a first one.
    person.around = Some(Around::QuickMenu);
    person.turn();
    assert!(person.panels.list.iter().all(|p| !p.again));
}

/// Two pictures of one world, taken together, as the gallery's list has them: under the name `world`.
fn two_of(world: &str) -> Vec<super::LoadedRecent> {
    ["one.png", "two.png"]
        .into_iter()
        .map(|file| {
            let path = std::path::PathBuf::from(file);
            super::LoadedRecent {
                source: crate::worlds::Picture::Shot { path: path.clone(), size: 1, width: 560 },
                key: path,
                world_id: "wrld_renamed".into(),
                title: world.into(),
                image: None,
                asked: false,
                has_view: false,
                session: false,
                picture: false,
                video: None,
                taken: 1_700_000_000,
                modified: 1_700_000_000,
                aspect: 16.0 / 9.0,
                at: None,
            }
        })
        .collect()
}

/// A set of one world's pictures open on the sheet, and the list read again with another name for that world (the visit history learns a name when the person joins; VRChat
/// renames worlds): the set is still open with both its pictures, under the new name. It showed empty until Back and opening it again (the second review of `window-quick`, F2).
#[test]
fn a_set_open_in_the_gallery_stays_when_its_world_is_renamed() {
    fn before(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        two_of("Sky Dream")
    }
    fn after(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        two_of("Sky Dream (Night)")
    }
    let mut person = Person::new();
    person.panels.recents.lister = Some(before);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Pictures);
    person.turns_until("the gallery's list", |p| p.panels.facts.recent.iter().count() == 1);
    assert_eq!(person.panels.facts.recent.get(0).map(|tile| tile.count), Some(2), "one tile for the two");
    person.press(Action::Capture(0));
    person.turns_until("the set, opened", |p| p.panels.facts.gallery_set.is_some());
    person.turns(2);
    assert_eq!(person.panels.facts.gallery_set.as_deref(), Some("Sky Dream"));
    assert_eq!(person.panels.facts.recent.iter().count(), 2, "its two pictures");
    // The library changed, and the world has another name in the list read for it.
    person.panels.recents.lister = Some(after);
    person.library = 1;
    person.turns_until("the list read again", |p| p.panels.recents.loaded.iter().all(|r| r.title == "Sky Dream (Night)") && p.panels.recents.rx.is_none());
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
    assert_eq!(person.panels.facts.recent.iter().count(), 2, "both are still in the set");
    assert_eq!(person.panels.facts.gallery_set.as_deref(), Some("Sky Dream (Night)"), "and its heading says the new name");
    // Back shows the whole gallery again, as it did.
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.facts.gallery_set, None);
    assert_eq!(person.panels.facts.recent.iter().count(), 1);
}

/// A panel on a sheet in VR is a headset's: a press on a capture goes to the 3D view, with Around me and Small here, and is never a flat picture on the page.
#[test]
fn the_panel_on_a_sheet_in_vr_is_a_headsets() {
    use crate::overlay::worlds::panel::Status;
    let mut worlds = crate::overlay::worlds::Worlds::alone(egui::Context::default());
    assert!(!worlds.status_for_test().headset, "alone, on a screen");
    let view = Status { headset: true, small: true, small_docked: true, shown: true, current: Some(7), ..Default::default() };
    worlds.relay_to(view);
    let status = worlds.status_for_test();
    assert!(status.headset && status.small && status.small_docked && status.shown);
    assert_eq!(status.current, Some(7));
}

/// Enzo: "if I made a research on the Youtube one and then went in the world page, when going back to the youtube one, I will still have the video results and scroll position".
#[test]
fn a_screen_is_as_it_was_left() {
    use orbiters_n4n0_core::menu::Page;
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Pictures);
    person.turns(2);
    // With no turn between: this empty list would bring it back within what it allows.
    person.panels.gallery_to = 60.0;
    person.panels.facts.gallery_scroll = 60.0;
    let snap = person.snap.clone();
    person.panels.open_sheet(Sheet::All, "All tools", &snap);
    assert_eq!(person.panels.facts.gallery_scroll, 0.0, "a screen of its own");
    person.panels.open_sheet(Sheet::Pictures, "Media", &snap);
    assert_eq!(person.panels.gallery_to, 60.0, "and that one where it was");
    person.panels.stage.host.menu.states_ready = true;
    person.panels.open_sheet(Sheet::Pictures, "Media", &snap);
    person.turns(2);
    // N4N0's page, on an inner page of it.
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Page(Target::States));
    person.turns(2);
    person.panels.stage.host.menu.page = Page::NewState;
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Page(Target::States));
    person.turns(2);
    assert_eq!(person.panels.stage.host.menu.page, Page::NewState);
}

/// Enzo: "a consistent back button on every page that will take us to the last screen". In one place, within a screen first, through the tabs, and off the sheet at the end.
#[test]
fn back_goes_to_the_last_screen_from_one_place() {
    use orbiters_n4n0_core::menu::Page;
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns(2);
    let place = |person: &Person| person.panels.all().find_map(|p| p.items.iter().find(|i| i.action == Action::Back).map(|i| i.rect));
    person.panels.stage.host.menu.states_ready = true;
    person.turns(2);
    let at = place(&person).expect("a Back on All tools");
    person.press(Action::Page(Target::States));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
    assert_eq!(place(&person), Some(at), "in the same place");
    // Further in it, it comes back within.
    person.panels.stage.host.menu.page = Page::NewState;
    person.turns(1);
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.stage.host.menu.page, Page::States);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "and on to the screen before");
    // Through the tiles and the tabs alike.
    person.press(Action::Pictures);
    person.turns(2);
    assert_eq!(place(&person), Some(at));
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All));
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None, "and off the sheet");
}

/// Enzo: "up down joystick ... scroll in scrollable pages". A stick at rest does nothing.
#[test]
fn the_stick_scrolls_what_is_on_the_sheet() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    person.panels.facts.worlds_visited = vec![Default::default(); 20];
    let max = super::panels::max_scroll(Sheet::Instances, &person.panels.facts);
    assert!(max > 100.0, "{max}");
    let snap = person.snap.clone();
    person.panels.stick(0.1, 0.1, &snap);
    assert_eq!(person.panels.gallery_to, 0.0, "at rest");
    person.panels.stick(-1.0, 0.1, &snap);
    assert_eq!(person.panels.gallery_to, 90.0, "down the page, pulled");
    person.panels.stick(1.0, 10.0, &snap);
    assert_eq!(person.panels.gallery_to, 0.0, "and no further than its start");
}

/// Enzo, on a Mac: two fingers on the trackpad should scroll "as smooth and natural as scrolling a webpage in Safari". Each event moves the list by its own amount, at
/// once, and macOS's momentum after the fingers too: nothing of ours is added (no steps, no easing, no row to come to rest on). Fingers laid again stop it where it shows;
/// past its end it gives, and comes back once let go; with Reduce motion it stops at its end. A mouse's wheel keeps its steps.
#[test]
fn a_trackpad_moves_the_list_with_the_fingers_and_macos_s_momentum_alone() {
    use super::Scrolled::{Fingers, Lifted, Momentum, Over};
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    // Forty worlds visited, as N4N0's menu lists them (the sheet's list is made from it at each turn).
    person.panels.stage.host.menu.instances = (0..40).map(|i| orbiters_n4n0_core::menu::InstanceRow { location: format!("wrld_{i}:1"), world: format!("World {i}"), at: 1_700_000_000 + i }).collect();
    person.turns(2);
    let max = super::panels::max_scroll(Sheet::Instances, &person.panels.facts);
    assert!(max > 1000.0, "{max}");
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    // The fingers, a frame at a time, in uneven amounts: after each, the list is where their sum has it.
    let mut want = 0.0f32;
    for i in 0..30 {
        let dy = -(1.3 + (i % 7) as f32 * 0.9);
        person.panels.scroll_precise(egui::vec2(0.0, dy), Fingers, Instant::now());
        want -= dy;
        person.turns(1);
        assert!((at(&person) - want).abs() < 1e-3, "frame {i}: {} for {want}", at(&person));
        assert!(person.panels.gliding());
    }
    // Lifted, then macOS's momentum, slowing: the list goes with it and with nothing else.
    person.panels.scroll_precise(egui::vec2(0.0, -6.0), Lifted, Instant::now());
    want += 6.0;
    person.turns(1);
    for i in 0..40 {
        let dy = -12.0 * 0.92f32.powi(i);
        person.panels.scroll_precise(egui::vec2(0.0, dy), Momentum, Instant::now());
        want -= dy;
        person.turns(1);
        assert!((at(&person) - want).abs() < 1e-3, "momentum {i}: {} for {want}", at(&person));
    }
    person.panels.scroll_precise(egui::Vec2::ZERO, Over, Instant::now());
    person.turns(20);
    assert!(!person.panels.gliding());
    assert!((at(&person) - want).abs() < 1e-3, "over: it rests where it is, no row to snap to: {} for {want}", at(&person));

    // A wheel's notch still steps, eased, to a row's top; fingers laid on it while it goes stop it there at once.
    person.panels.wheel(-1.0);
    person.turns(1);
    let mid = at(&person);
    assert!(mid > want && mid < want + 180.0, "on its way: {mid}");
    person.panels.scroll_precise(egui::Vec2::ZERO, Fingers, Instant::now());
    person.turns(10);
    assert_eq!(at(&person), mid, "laid fingers hold it where it was");
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, Instant::now());
    std::thread::sleep(Duration::from_millis(80));
    person.turns(3);
    assert!(!person.panels.gliding(), "lifted with no momentum after it: over");
    assert_eq!(at(&person), mid);

    // Past the start: it gives, less and less, and comes back once let go.
    let mut shown = Vec::new();
    for _ in 0..40 {
        person.panels.scroll_precise(egui::vec2(0.0, 80.0), Fingers, Instant::now());
        person.turns(1);
        shown.push(at(&person));
    }
    let past = *shown.last().unwrap();
    // (Apple's rubber band: of a pull twice the list's view, half the view shows; never as far as the view)
    let length = super::panels::list_length(Sheet::Instances, &person.panels.facts);
    assert!(past < -0.4 * length && past > -0.6 * length, "it gives, and only so far: {past} of {length}");
    assert!(shown.windows(2).all(|w| w[1] <= w[0]), "and goes the fingers' way: {shown:?}");
    person.panels.scroll_precise(egui::Vec2::ZERO, Over, Instant::now());
    person.turns(80);
    assert_eq!(at(&person), 0.0, "back at its start");

    // With Reduce motion it stops at its end.
    person.panels.elastic = false;
    person.panels.scroll_precise(egui::vec2(0.0, 50.0), Fingers, Instant::now());
    person.turns(1);
    assert_eq!(at(&person), 0.0);
    person.panels.scroll_precise(egui::vec2(0.0, -25.0), Fingers, Instant::now());
    person.turns(1);
    assert_eq!(at(&person), 25.0, "and comes back with the fingers' first move");
}

/// Enzo, on a Mac: "the scroll is much better but I would like you to add the apple like scroll stretch / bounce, to make it feel more natural to mac users. Also note that
/// vrchat also have that effect". Carried into its end by macOS's momentum, a list goes past it in proportion to its speed and springs back with no swing, the rest of the
/// momentum ignored; pulled past an end by the fingers it follows Apple's rubber band, and let go it is home in about half a second; every list that scrolls does it, a short
/// one too.
#[test]
fn a_trackpad_s_list_stretches_and_bounces_as_apple_s_does() {
    use super::Scrolled::{Fingers, Lifted, Momentum, Over};
    use crate::overlay::elastic::{PAST_SPEED, RETURN};
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    person.panels.stage.host.menu.instances = (0..40).map(|i| orbiters_n4n0_core::menu::InstanceRow { location: format!("wrld_{i}:1"), world: format!("World {i}"), at: 1_700_000_000 + i }).collect();
    person.turns(2);
    let max = super::panels::max_scroll(Sheet::Instances, &person.panels.facts);
    let length = super::panels::list_length(Sheet::Instances, &person.panels.facts);
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    let t0 = Instant::now();
    let ms = |n: u64| t0 + Duration::from_millis(n);
    // (a turn moves the springs 11 ms on)
    const TURN: f32 = 0.011;

    // 200 short of its end, the fingers lift and macOS's momentum goes on at 1500 units a second (12 every 8 ms), more of it than there is list.
    person.panels.scroll_precise(egui::vec2(0.0, -(max - 200.0)), Fingers, ms(0));
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, ms(8));
    let mut trace = Vec::new();
    for i in 0..60u64 {
        person.panels.scroll_precise(egui::vec2(0.0, -12.0), Momentum, ms(16 + 8 * i));
        person.turns(1);
        trace.push(at(&person));
        // (home before macOS's momentum has ended: at rest, whatever more of it comes)
        assert!(person.panels.gliding() || at(&person) == max, "drawn at each of the display's frames while it moves ({i})");
    }
    person.panels.scroll_precise(egui::Vec2::ZERO, Over, ms(16 + 8 * 60));
    for _ in 0..80 {
        person.turns(1);
        trace.push(at(&person));
    }
    let reached = trace.iter().position(|x| *x > max).expect("it went past its end");
    let peak_at = (reached..trace.len()).max_by(|a, b| trace[*a].total_cmp(&trace[*b])).unwrap();
    let peak = trace[peak_at] - max;
    let want = 1500.0 / (RETURN * std::f32::consts::E);
    assert!(peak > 0.7 * want && peak < 1.4 * want, "past its end in proportion to its speed: {peak} for {want}");
    assert!(trace[reached..peak_at].windows(2).all(|w| w[1] >= w[0]) && trace[peak_at..].windows(2).all(|w| w[1] <= w[0]), "out, then back, with no swing: {:?}", &trace[reached..]);
    assert!(trace[reached..].iter().all(|x| *x >= max - 0.01), "never back into the list beyond its end");
    let home = trace.iter().skip(peak_at).position(|x| *x == max).expect("it came home");
    let back = home as f32 * TURN;
    println!("momentum into the end: {peak:.1} past (wanted {want:.1}), home {back:.2} s after its furthest");
    assert!((0.3..0.6).contains(&back), "home in about half a second: {back} s");
    assert!(!person.panels.gliding(), "and at rest: the loop turns as before");

    // Pulled past its start by the fingers: Apple's rubber band; let go, home in about half a second, with no swing.
    let start = at(&person);
    person.panels.scroll_precise(egui::vec2(0.0, start), Fingers, ms(2000));
    let mut pulled = 0.0;
    for i in 0..10u64 {
        person.panels.scroll_precise(egui::vec2(0.0, 15.0), Fingers, ms(2008 + 8 * i));
        pulled += 15.0;
        person.turns(1);
        let apple = -(1.0 - 1.0 / (pulled * 0.55 / length + 1.0)) * length;
        assert!((at(&person) - apple).abs() < 0.01, "{} for Apple's {apple}", at(&person));
    }
    let stretched = at(&person);
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, ms(2090));
    let mut back = vec![at(&person)];
    while at(&person) != 0.0 {
        person.turns(1);
        back.push(at(&person));
        assert!(back.len() < 200, "it never came home: {back:?}");
    }
    let took = (back.len() - 1) as f32 * TURN;
    println!("let go {stretched:.1} past its start: home in {took:.2} s");
    // (out a little further at the speed it was let go at, then home)
    let furthest = (0..back.len()).min_by(|a, b| back[*a].total_cmp(&back[*b])).unwrap();
    assert!((0.3..0.65).contains(&took) && back[furthest..].windows(2).all(|w| w[1] >= w[0]) && back.iter().all(|x| *x <= 0.0), "{took} s: {back:?}");
    // What was left of the momentum after the bounce took over is nothing, until the fingers come again.
    person.panels.scroll_precise(egui::vec2(0.0, -12.0), Momentum, ms(2200));
    person.turns(1);
    assert_eq!(at(&person), 0.0);
    assert!(PAST_SPEED / (RETURN * std::f32::consts::E) < 0.2 * length, "however fast, never far past");

    // Every list that scrolls gives past its ends and comes back, a short one too.
    for sheet in [Sheet::Pictures, Sheet::Instances, Sheet::Results, Sheet::VideoHistory, Sheet::AvatarGun, Sheet::Social] {
        assert!(super::panels::scrolls(sheet));
        person.panels.open_sheet(sheet, "", &person.snap);
        if sheet == Sheet::Results {
            // (YouTube's results are the menu's page of them, as a search leaves it)
            person.panels.stage.host.open(&person.snap);
            person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results;
        }
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(sheet));
        let max = super::panels::max_scroll(sheet, &person.panels.facts);
        let t = Instant::now();
        person.panels.scroll_precise(egui::vec2(0.0, 60.0), Fingers, t);
        person.turns(1);
        assert!(at(&person) < -10.0, "{sheet:?}: it gives past its start ({})", at(&person));
        person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, t + Duration::from_millis(8));
        person.turns(80);
        assert_eq!(at(&person), 0.0, "{sheet:?}: and comes back");
        person.panels.scroll_precise(egui::vec2(0.0, -(max + 60.0)), Fingers, Instant::now());
        person.turns(1);
        assert!(at(&person) > max + 10.0, "{sheet:?}: past its end ({max}: {})", at(&person));
        person.panels.scroll_precise(egui::Vec2::ZERO, Over, Instant::now());
        person.turns(80);
        assert_eq!(at(&person), max, "{sheet:?}: and back");
    }
    // A page that does not scroll is left alone.
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    person.turns(2);
    person.panels.scroll_precise(egui::vec2(0.0, 60.0), Fingers, Instant::now());
    assert_eq!(at(&person), 0.0);
    assert!(!person.panels.gliding());
}

/// The Instances page up beside VRChat's Quick Menu, forty visits long, for what a hand does to its list.
fn instances_page() -> Person {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    person.panels.stage.host.menu.instances = (0..40).map(|i| orbiters_n4n0_core::menu::InstanceRow { location: format!("wrld_{i}:1"), world: format!("World {i}"), at: 1_700_000_000 + i }).collect();
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    person
}

/// The pointer where a point of the page is (its units: 1024 by 576), as the Mac and Windows find what is under it ([`super::desk_shared::hit`]).
#[cfg(any(windows, target_os = "macos"))]
fn point_at_page(person: &mut Person, x: f32, y: f32) {
    let page = person.panels.takeover.as_ref().expect("a page").placed.rect;
    let p = page.min + egui::vec2(x / 1024.0 * page.width(), y / 576.0 * page.height());
    let on = super::desk_shared::hit(&person.panels, p);
    person.panels.hover(on);
}

/// Enzo, on 0.3.13-dev.10 with his own hands: "if I drag it by keeping the mouse pressed, it abruptly stops". Fingers resting on a MacBook's trackpad while its button is
/// pressed (macOS says so with a scroll's MayBegin, and its Cancelled when they lift, maybe seconds later) are no hold of the list: the drag has it, follows the pointer one
/// to one, and let go while moving it is thrown on at once; the fingers lifting afterwards do not take it back to where it was before the drag.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_held_drag_throws_whatever_fingers_rest_on_the_trackpad() {
    use super::Scrolled::{Fingers, Lifted};
    let mut person = instances_page();
    // (the speed it is thrown at is the pointer's on the turns' own clock, whatever the machine's load)
    person.on_a_clock();
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    (person.panels.facts.gallery_scroll, person.panels.gallery_to) = (300.0, 300.0);
    person.turns(2);
    // A thumb laid on the trackpad, and the button pressed on the list.
    let now = person.now();
    person.panels.scroll_precise(egui::Vec2::ZERO, Fingers, now);
    point_at_page(&mut person, 512.0, 420.0);
    person.turns(1);
    let snap = person.snap.clone();
    person.panels.press(&snap);
    assert!(person.panels.drag.is_some(), "a press on the list may be a drag");
    // (the loop's next turn: where the pointer is when pressed)
    point_at_page(&mut person, 512.0, 420.0);
    person.turns(1);
    // Up the page, 20 units a turn (8 ms): down the list, one to one.
    for i in 1..=12 {
        point_at_page(&mut person, 512.0, 420.0 - 20.0 * i as f32);
        person.turns(1);
    }
    let let_go = at(&person);
    assert!((let_go - 540.0).abs() < 0.5, "the list went with the pointer: {let_go}");
    person.panels.release();
    person.turns(10);
    let thrown = at(&person);
    assert!(thrown > let_go + 60.0, "let go moving, it is thrown on at once, whatever rests on the trackpad: {let_go} then {thrown}");
    // The thumb lifts (macOS's Cancelled): nothing of it.
    let now = person.now();
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, now);
    person.turns(1);
    assert!(at(&person) >= thrown, "the fingers lifting do not take the list back to where it was before the drag: {thrown} then {}", at(&person));
}

/// A trackpad's points and the pointer held on the list move it alike, one to one with what is under them: in the page's own units, 1024 across its place (the menu's,
/// which a trackpad's points were turned into before, took its list 0.69 of the way the fingers went).
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_trackpad_and_a_held_drag_move_a_list_alike() {
    use super::Scrolled::{Fingers, Lifted};
    let mut person = instances_page();
    let page = person.panels.takeover.as_ref().expect("a page").placed.rect;
    let unit = person.panels.page_unit().expect("the page's place");
    assert!((unit - page.width() / 1024.0).abs() < 1e-4 && (unit - page.height() / 576.0).abs() < 0.01, "{unit} {page:?}");
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    // 150 pixels of the game's picture, up: down the list.
    (person.panels.facts.gallery_scroll, person.panels.gallery_to) = (300.0, 300.0);
    person.turns(2);
    let t0 = Instant::now();
    person.panels.scroll_precise(egui::vec2(0.0, -150.0 / unit), Fingers, t0);
    let fingers = at(&person) - 300.0;
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, t0 + Duration::from_millis(8));
    person.turns(10);
    (person.panels.facts.gallery_scroll, person.panels.gallery_to) = (300.0, 300.0);
    person.turns(2);
    point_at_page(&mut person, 512.0, 420.0);
    person.turns(1);
    let snap = person.snap.clone();
    person.panels.press(&snap);
    point_at_page(&mut person, 512.0, 420.0);
    person.turns(1);
    point_at_page(&mut person, 512.0, 420.0 - 150.0 / unit);
    person.turns(1);
    let held = at(&person) - 300.0;
    person.panels.release();
    assert!((fingers - held).abs() < 0.5 && (held - 150.0 / unit).abs() < 0.5, "the fingers took it {fingers}, the pointer {held}, of {}", 150.0 / unit);
}

/// "It abruptly stops": a drag held past the page's edge, or over another part of ours, goes on with the pointer as on an iPhone, past the list's start on Apple's band;
/// let go out there, it springs home.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_held_drag_follows_the_pointer_off_the_page_and_springs_home() {
    let mut person = instances_page();
    person.on_a_clock();
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    let (max, length) = (super::panels::max_scroll(Sheet::Instances, &person.panels.facts), super::panels::list_length(Sheet::Instances, &person.panels.facts));
    assert_eq!(at(&person), 0.0);
    point_at_page(&mut person, 512.0, 480.0);
    person.turns(1);
    let snap = person.snap.clone();
    person.panels.press(&snap);
    assert!(person.panels.drag.is_some());
    point_at_page(&mut person, 512.0, 480.0);
    person.turns(1);
    // Down the page 400 units, 25 a turn, off its foot after a hundred.
    for i in 1..=16 {
        point_at_page(&mut person, 512.0, 480.0 + 25.0 * i as f32);
        person.turns(1);
        let want = crate::overlay::elastic::band(-25.0 * i as f32, max, length);
        assert!((at(&person) - want).abs() < 0.5, "{i}: the list on Apple's band with the pointer, off the page too: {} for {want}", at(&person));
    }
    person.panels.release();
    point_at_page(&mut person, 512.0, 900.0);
    // (home within the 0.66 s of its spring's time that 60 turns of 11 ms gave it before its turns kept their own clock)
    let let_go = person.now();
    while person.now().duration_since(let_go) < Duration::from_millis(660) {
        person.turn();
    }
    assert_eq!(at(&person), 0.0, "let go off the page, it springs home");
    assert!(!person.panels.gliding());
}

/// Enzo: "when I scroll with the trackpad, it stays stuck at the top of the stretch". Pulled past its start, the fingers still, the list stays stretched; but a gesture
/// whose end never reached the page (it went to whatever window was under the pointer, or was read in a turn the mouse was not ours) leaves it so for a moment at
/// most: no event for half a second, and it springs home.
#[test]
fn a_stretch_whose_end_is_never_heard_springs_home_soon() {
    use super::Scrolled::Fingers;
    let mut person = instances_page();
    // (its time is the turns' own, a Mac display's frame each: on wall time, under the release gate's load, its turns slowed past the second it allows)
    person.on_a_clock();
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    for _ in 0..10 {
        let now = person.now();
        person.panels.scroll_precise(egui::vec2(0.0, 30.0), Fingers, now);
        person.turns(1);
    }
    let stretched = at(&person);
    assert!(stretched < -40.0, "{stretched}");
    // The fingers held still a moment: it stays.
    let began = person.now();
    let since = |p: &Person| p.now().duration_since(began);
    while since(&person) < Duration::from_millis(250) {
        person.turns(1);
    }
    assert_eq!(at(&person), stretched, "held still, it stays where the fingers have it");
    // Their end never heard: home within a second of the last event.
    while at(&person) != 0.0 {
        person.turns(1);
        assert!(since(&person) < Duration::from_millis(1100), "stretched {} s after the last event: {}", since(&person).as_secs_f32(), at(&person));
    }
    println!("home {:.2} s after the last event", since(&person).as_secs_f32());
    assert!(!person.panels.gliding());
}

/// A real trackpad's own order: the fingers past the start, lifted with no movement (Ended, nothing in it), macOS's momentum beginning a few milliseconds later and going
/// on, cut short by fingers laid again (MayBegin, then their Cancelled), with no end of the momentum ever said. The list springs home once, without fighting the momentum,
/// and is at rest; the next scroll goes with the fingers from where it is.
#[test]
fn a_trackpad_s_real_order_of_events_leaves_no_list_stretched() {
    use super::Scrolled::{Fingers, Lifted, Momentum};
    let mut person = instances_page();
    let at = |p: &Person| p.panels.facts.gallery_scroll;
    let t0 = Instant::now();
    let ms = |n: u64| t0 + Duration::from_millis(n);
    for i in 0..12u64 {
        person.panels.scroll_precise(egui::vec2(0.0, 25.0), Fingers, ms(8 * i));
        person.turns(1);
    }
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, ms(100));
    let mut trace = vec![at(&person)];
    for i in 0..20u64 {
        person.panels.scroll_precise(egui::vec2(0.0, 20.0 * 0.9f32.powi(i as i32)), Momentum, ms(104 + 8 * i));
        person.turns(1);
        trace.push(at(&person));
    }
    // Fingers laid while it comes back, lifted without moving: it goes on home from where it is.
    person.panels.scroll_precise(egui::Vec2::ZERO, Fingers, ms(300));
    person.turns(2);
    person.panels.scroll_precise(egui::Vec2::ZERO, Lifted, ms(330));
    for _ in 0..80 {
        person.turns(1);
        trace.push(at(&person));
    }
    let furthest = (0..trace.len()).min_by(|a, b| trace[*a].total_cmp(&trace[*b])).unwrap();
    assert!(trace[furthest..].windows(2).all(|w| w[1] >= w[0] - 1e-3), "home with no fight: {trace:?}");
    assert_eq!(at(&person), 0.0, "{trace:?}");
    assert!(!person.panels.gliding(), "and at rest");
    person.panels.scroll_precise(egui::vec2(0.0, -40.0), Fingers, Instant::now());
    person.turns(1);
    assert_eq!(at(&person), 40.0, "the next scroll from where it is");
}

/// Every list a trackpad scrolls on a Mac's overlay, each as its tile opens it: the sheets' lists, and Worlds' own (the first tile of the wing, and the one Enzo opens most).
const SCROLLED_BY_A_TRACKPAD: [Sheet; 7] = [Sheet::Worlds, Sheet::Instances, Sheet::Pictures, Sheet::Results, Sheet::VideoHistory, Sheet::AvatarGun, Sheet::Social];

/// `sheet` up beside VRChat's Quick Menu, its list long where it can be, at rest at its start, and nothing of its opening still moving (a page that fades in is drawn at each
/// frame meanwhile, which once hid a list that nothing else drew).
fn scrolled_page(sheet: Sheet) -> Person {
    let mut person = instances_page();
    // (what a hand does to a list is timed on the turns' own clock: [`turns_for`])
    person.on_a_clock();
    match sheet {
        Sheet::Instances => {}
        Sheet::Worlds => {
            person.press(Action::Worlds);
            person.turns(2);
            let listing = (1..=40).map(|i| format!(r#"{{"slot":{i},"key":{i},"id":{i},"worldId":"wrld_00000000-0000-4000-8000-{i:012}","name":"W{i}","author":"a","uploader":"b","view":{{"position":[0,1,0],"target":[0,1,1]}}}}"#)).collect::<Vec<_>>().join(",");
            let entries = crate::overlay::worlds::catalog::parse(&format!(r#"{{"previews":[{listing}],"feedback":{{}}}}"#)).unwrap();
            person.panels.stage.worlds.as_ref().expect("Worlds' page").listing_for_test(entries);
        }
        _ => {
            person.panels.open_sheet(sheet, "", &person.snap);
            if sheet == Sheet::Results {
                person.panels.stage.host.open(&person.snap);
                person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results;
            }
        }
    }
    let began = person.now();
    while person.now().duration_since(began) < Duration::from_millis(700) {
        person.turn();
    }
    assert_eq!(person.panels.facts.sheet, Some(sheet));
    assert_eq!(list_of(&person), 0.0, "{sheet:?}");
    person
}

/// Where the list on the page is, past its ends too.
fn list_of(person: &Person) -> f32 {
    match (person.panels.facts.sheet, person.panels.stage.worlds.as_ref()) {
        (Some(Sheet::Worlds), Some(worlds)) => worlds.list_scroll(),
        _ => person.panels.facts.gallery_scroll,
    }
}

thread_local! {
    /// Where the list was after each turn of [`turns_for`] and [`pad`], since [`seen_since`] last took them.
    static SEEN: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The loop's turns, one every 8 ms on the person's own clock as a Mac's display has them while a list moves, for `ms` of it: the same turns whatever the
/// machine's load (on wall time, a loaded machine took fewer and longer ones, and a list's spring, which moves by its turns' time, went home in fewer frames).
fn turns_for(person: &mut Person, ms: u64) {
    assert!(person.at.is_some(), "a hand's turns are timed on the person's own clock (Person::on_a_clock)");
    let began = person.now();
    while person.now().duration_since(began) < Duration::from_millis(ms) {
        person.turn();
        SEEN.with(|s| s.borrow_mut().push(list_of(person)));
    }
}

/// Where the list was at each turn since this was last asked.
fn seen_since() -> Vec<f32> {
    SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// A trackpad's event as macOS orders and times them (120 a second), and a turn of the loop after it.
fn pad(person: &mut Person, dy: f32, how: super::Scrolled) {
    let now = person.now();
    person.panels.scroll_precise(egui::vec2(0.0, dy), how, now);
    turns_for(person, 1);
}

/// What is wrong with a list's way home, from where it was at each turn of the hands and after them (`hands` turns of the first): it went past its start, it is home at
/// rest within `within_ms` of the hands' end, and once on its way it went on at every frame as Apple's spring does (a list drawn only when something else of its page
/// is, sat stretched and then jumped home, or never came).
/// `held_in_hands`: fingers laid at rest during the hands held it where it was (as they should), so its way home is judged from the hands' end.
fn way_home(seen: &[f32], hands: usize, within_ms: u64, held_in_hands: bool) -> Option<String> {
    let out = seen.iter().copied().fold(0.0f32, f32::min);
    if out > -5.0 {
        return Some(format!("never past its start ({out:.1})"));
    }
    let last_off = seen.iter().rposition(|x| *x != 0.0)?;
    if seen[last_off] != 0.0 && last_off + 1 == seen.len() {
        return Some(format!("still {:.1} past its start {} ms after the hands", -seen[last_off], (seen.len() - hands) * 8));
    }
    if (last_off + 1).saturating_sub(hands) as u64 * 8 > within_ms {
        return Some(format!("home only {} ms after the hands", (last_off + 1 - hands) * 8));
    }
    // Once on its way home from its furthest (held there by fingers at rest a moment, as it should be), never three frames at the same place.
    let furthest = if held_in_hands { hands.saturating_sub(1).min(last_off) } else { (0..=last_off).min_by(|a, b| seen[*a].total_cmp(&seen[*b])).unwrap() };
    let furthest = (furthest..=last_off).find(|i| seen[*i] != seen[furthest]).map_or(last_off, |i| i - 1);
    let way = &seen[furthest..=last_off + 1];
    let steps = way.windows(2).filter(|w| w[0] != w[1]).count();
    if way[0] < -20.0 && steps < 8 {
        return Some(format!("jumped home from {:.1} past its start in {steps} steps: {way:?}", -way[0]));
    }
    let mut still = 0;
    for w in way.windows(2) {
        still = if w[0] == w[1] { still + 1 } else { 0 };
        if still >= 3 {
            return Some(format!("stood {:.1} past its start on its way home: {:?}", -w[0], &seen[furthest..=last_off + 1]));
        }
    }
    None
}

/// Enzo, on 0.3.13-dev.13 in VRChat: "there's still the same issue of the scroll getting stuck at the stretch position", and his session's log had no line of any scroll:
/// what he scrolled was not the list that dev.13's cases ran over. The hands of `check.py --only hands`, in the order and with the silences a MacBook's trackpad gives them,
/// over every list a trackpad scrolls: fingers lifted held still (Ended, nothing in it, then nothing at all); lifted moving, macOS's momentum after them, its end never said;
/// the momentum cut short by fingers laid and lifted without moving (MayBegin, Cancelled); no end at all (it went to the game's window under the pointer); the pointer gone
/// off the page, its end handed on from a turn the mouse was not ours. Past its start, each list comes home soon after the last of it, at each frame, and rests.
#[test]
fn every_list_a_trackpad_scrolls_comes_home_whatever_the_hands_do() {
    use super::Scrolled::{Fingers, Lifted, Momentum};
    type Hands = fn(&mut Person);
    let cases: [(&str, u64, Hands); 5] = [
        ("lifted held still", 750, |p| {
            pad(p, 0.0, Fingers);
            for _ in 0..30 {
                pad(p, 10.0, Fingers);
            }
            turns_for(p, 250);
            pad(p, 0.0, Lifted);
        }),
        ("lifted moving, the momentum's end never said", 1000, |p| {
            pad(p, 0.0, Fingers);
            for _ in 0..12 {
                pad(p, 14.0, Fingers);
            }
            pad(p, 0.0, Lifted);
            for i in 0..40 {
                pad(p, (20.0 * 0.92f32.powi(i)).max(1.0), Momentum);
            }
        }),
        ("the momentum cut short by fingers laid and lifted without moving", 800, |p| {
            pad(p, 0.0, Fingers);
            for _ in 0..6 {
                pad(p, 14.0, Fingers);
            }
            pad(p, 0.0, Lifted);
            for i in 0..25 {
                pad(p, (30.0 * 0.94f32.powi(i)).max(1.0), Momentum);
            }
            pad(p, 0.0, Fingers);
            turns_for(p, 150);
            pad(p, 0.0, Lifted);
        }),
        ("no end at all", 1000, |p| {
            pad(p, 0.0, Fingers);
            for _ in 0..20 {
                pad(p, 10.0, Fingers);
            }
        }),
        ("the pointer gone off the page, its end handed on", 1000, |p| {
            pad(p, 0.0, Fingers);
            for _ in 0..20 {
                pad(p, 10.0, Fingers);
            }
            turns_for(p, 60);
            let now = p.now();
            p.panels.scroll_ended_away(Lifted, now);
        }),
    ];
    let mut failed = Vec::new();
    for sheet in SCROLLED_BY_A_TRACKPAD {
        let mut person = scrolled_page(sheet);
        for (name, within_ms, hands) in cases {
            let held_in_hands = name.starts_with("the momentum cut short");
            seen_since();
            hands(&mut person);
            let mut seen = seen_since();
            let during = seen.len();
            turns_for(&mut person, within_ms + 300);
            seen.extend(seen_since());
            if let Some(wrong) = way_home(&seen, during, within_ms, held_in_hands).or_else(|| person.panels.gliding().then(|| "not at rest".to_string())) {
                failed.push(format!("{sheet:?}, {name}: {wrong}"));
            }
            turns_for(&mut person, 100);
        }
    }
    assert!(failed.is_empty(), "lists left stretched:\n{}", failed.join("\n"));
}

/// The last guard, on every list a trackpad scrolls: one shown past its start, with no button on it and no scroll event for 0.4 s, goes home by its spring whatever else
/// says it is held: forced so (the trackpad still holding it as if it had just heard of it, nothing thrown, nothing of its page to paint), each comes home within a second,
/// at each frame, and rests.
#[test]
fn a_list_stretched_with_nothing_on_it_goes_home_whatever_its_state_says() {
    let mut failed = Vec::new();
    for sheet in SCROLLED_BY_A_TRACKPAD {
        let mut person = scrolled_page(sheet);
        seen_since();
        let now = person.now();
        person.panels.held_stretched_for_test(80.0, now);
        let held = list_of(&person);
        turns_for(&mut person, 1300);
        let seen = seen_since();
        let wrong = (held > -70.0).then(|| format!("not stretched ({held})")).or_else(|| way_home(&seen, 1, 1000, false)).or_else(|| person.panels.gliding().then(|| "not at rest".into()));
        // (nothing heard of it for less than the guard's time: it stays where the fingers have it)
        if seen.iter().take(30).any(|x| *x != held) && seen.len() > 60 {
            failed.push(format!("{sheet:?}: let go before 0.4 s of silence: {:?}", &seen[..30]));
        }
        if let Some(wrong) = wrong {
            failed.push(format!("{sheet:?}: {wrong}"));
        }
    }
    assert!(failed.is_empty(), "lists left stretched:\n{}", failed.join("\n"));
}

/// Enzo: "the hole is glitchy and I don't see the 3D view behind it". What is submitted for the sheet's page and its back, by the same painting as in a headset, read back at the hole. This says
/// the pictures are clear there: what becomes of them in the compositor only `vr-test.log` can say.
///
/// The page's hole holds one thing by design: in the modern look, a shade along its top edge ([`crate::overlay::worlds::panel::hole_shade`], the panel's thickness).
/// It is drawn with the world's details, so a hole whose world is not listed has none. This test once picked a world by an id only (7) and so met the shade
/// only when this computer's own world lists, loading in the background, happened to hold a world of that id by the time the hole opened: under load they
/// did, and its top row read 42 (the shade's fourth band), failing release runs from dev.45 on (done4-hole-test.md). The world is now given, so the page is
/// the one a person sees whatever loads meanwhile, and every pixel of the hole is checked against exactly what is meant there.
#[test]
fn the_hole_is_clear_in_what_is_submitted() {
    use crate::overlay::worlds::panel::{hole_shade, Status, HOLE_SHADE_BAND, HOLE_SHADE_BANDS};
    // A page's alpha at a point of it, in its units.
    fn alpha(panel: &super::Panel, x: f32, y: f32) -> u8 {
        let zoom = panel.px[0] as f32 / panel.logical.x;
        panel.pixels()[((y * zoom) as usize * panel.px[0] as usize + (x * zoom) as usize) * 4 + 3]
    }
    // What is wrong with the page's hole: below its shade (and clear of the frame's corner marks, which lie on its corners) nothing at all; in the shade, each
    // band exactly as dark as it is meant to be, and nothing of the page; in the retro look, no shade.
    fn page_hole(person: &Person, retro: bool) -> Vec<String> {
        let page = person.panels.takeover.as_ref().unwrap();
        let h = person.panels.stage.worlds.as_ref().and_then(|w| w.small_hole()).expect("the hole open");
        let shade = if retro { 0.0 } else { HOLE_SHADE_BAND * HOLE_SHADE_BANDS as f32 };
        let xs: Vec<f32> = (0..9).map(|i| h.left() + 40.0 + (h.width() - 80.0) * i as f32 / 8.0).collect();
        let mut wrong = Vec::new();
        // From 2 units in: the frame's edge is soft by a pixel (the retro look's restyle leaves 6 of 255 on the first unit in).
        let mut y = h.top() + shade + 2.0;
        while y < h.bottom() - 2.0 {
            for &x in &xs {
                let a = alpha(page, x, y);
                if a != 0 {
                    wrong.push(format!("({x}, {y}) {a} below the shade"));
                }
            }
            y += 4.0;
        }
        for band in 0..HOLE_SHADE_BANDS {
            let y = h.top() + (band as f32 + 0.5) * HOLE_SHADE_BAND;
            let meant = if retro { 0.0 } else { hole_shade(band) * 255.0 };
            for &x in &xs {
                let a = alpha(page, x, y);
                if (a as f32 - meant).abs() > 1.5 {
                    wrong.push(format!("({x}, {y}) {a} in shade band {band}, meant {meant:.0}"));
                }
            }
        }
        wrong
    }
    // At rest, and with its side panel still on its way in (a capture shows docked at once, as a world is pressed): in the same turn the hole opens, all of it
    // is as it should be on the page and clear on its back. dev.21's run once found the page still solid there: the page waited for its own 22 ms while the back did not.
    for (retro, sliding) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut person = Person::new();
        let mut snap = (*person.snap).clone();
        if retro {
            snap.settings.orbit.theme = orbiters_core::settings::MenuLook::Retro;
        }
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Worlds);
        person.turns(2);
        let found = orbiters_core::maps::FoundWorld { world: orbiters_core::maps::World { world_id: "wrld_hole".into(), name: "Hole".into(), ..Default::default() }, ..Default::default() };
        let entry = crate::overlay::worlds::catalog::Entry::world(&found, None, Default::default());
        let id = entry.id;
        let worlds = person.panels.stage.worlds.as_mut().unwrap();
        worlds.pick_for_test(entry);
        if sliding {
            worlds.slide_world_in_for_test(id);
        }
        // Painted just now, without its hole: the next paint is within the page's own 22 ms, whatever the machine's speed.
        person.turn();
        let docked = Status { headset: true, small: true, small_docked: true, shown: true, current: Some(id), ..Default::default() };
        let _ = person.panels.world_relay(docked.clone());
        person.turn();
        let [page_middle, page_outside, back_middle, back_outside] = person.panels.hole_alphas();
        let (_, back) = person.panels.hole_alphas_across();
        println!("hole, retro {retro} sliding {sliding}: page {page_middle:?} outside {page_outside:?}, back {back_middle:?} outside {back_outside:?}; back across {back:?}");
        let wrong = page_hole(&person, retro);
        assert!(wrong.is_empty(), "the page, retro {retro} sliding {sliding}: {wrong:?}");
        assert!(!back.is_empty() && back.iter().all(|a| *a == Some(0)), "its back, retro {retro} sliding {sliding}: {back:?}");
        assert!(page_outside.is_some_and(|a| a > 200), "and solid around it: {page_outside:?}");
        assert!(back_outside.is_some_and(|a| a > 200), "{back_outside:?}");
        // And it stays so, turn after turn.
        for _ in 0..6 {
            let _ = person.panels.world_relay(docked.clone());
            person.turn();
        }
        let wrong = page_hole(&person, retro);
        let (_, back) = person.panels.hole_alphas_across();
        assert!(wrong.is_empty() && back.iter().all(|a| *a == Some(0)), "later, retro {retro} sliding {sliding}: {wrong:?} {back:?}");
    }
}

/// A cache budget smaller than its newest part must evict that part too.
#[test]
fn a_resting_part_larger_than_the_budget_is_dropped() {
    let mut person = Person::new();
    let panel = super::Panel::new(zones::in_units(Zone::WingWorlds), 2.0, 0, false);
    let bytes = panel.bytes();
    assert!(bytes > 0);
    person.panels.rest(panel);
    person.panels.hold_at_most(bytes - 1);
    assert_eq!(person.panels.resting(), (0, 0));
}

/// Removing artwork must repaint even when the song and its position stay unchanged.
#[test]
fn the_song_s_picture_disappearing_paints_all_tools_again() {
    use crate::overlay::menu_pages::sample_media;
    fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        Vec::new()
    }
    let mut person = Person::with_a_song();
    person.panels.recents.lister = Some(none);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns_until_at_rest("its parts at rest");
    person.turns(10);
    assert_eq!(turn_of(&mut person.panels, &person.snap, person.around, 0), [], "at rest");
    // Only the artwork disappears; all other facts stay the same.
    let mut media = sample_media();
    media.art = None;
    person.panels.media.stand_in(crate::media::Reading { media: Some(media), volume: Some(orbiters_n4n0_core::menu::Volume { percent: 40, muted: false }), art: None });
    let mut handed = Vec::new();
    for _ in 0..20 {
        handed.extend(turn_of(&mut person.panels, &person.snap, person.around, 0).into_iter().map(|h| h.0));
    }
    // The wing is away while a sheet is up (Enzo, 2026-11-11): All tools has what plays.
    assert!(handed.contains(&Zone::Takeover), "All tools: {handed:?}");
    // An announced image which has not arrived must not bring back painting every turn.
    let mut media = sample_media();
    media.art = Some("art:unavailable".into());
    person.panels.media.stand_in(crate::media::Reading { media: Some(media), volume: Some(orbiters_n4n0_core::menu::Volume { percent: 40, muted: false }), art: None });
    person.turns(10);
    for _ in 0..10 {
        person.panels.follow(&person.snap, 0);
        assert!(person.panels.all().all(|p| !p.dirty), "unavailable art must stay at rest");
        person.turn();
    }

}


/// REQUEST19 2: YouTube's page has History in its own head row (on its search in the place of the menu's own Back, on its
/// results before the search; nowhere else); it opens the page of the videos played in worlds with YouTube's tab still lit; a
/// video there is copied and dropped through N4N0's menu's own commands, as a result is; and the head's Back or the page's own
/// way back return to YouTube as it was.
#[test]
fn youtube_s_history_opens_plays_again_and_goes_back() {
    use super::panels::{history_sheet, Look};
    use crate::ipc::N4n0Command;
    use orbiters_n4n0_core::menu::Page;
    // Points at the takeover's page at `at` (its units), presses and lets go, a turn each.
    fn press_page_at(person: &mut Person, at: egui::Pos2) {
        let page = person.panels.all().count() - 1;
        person.panels.hover(Some((page, at)));
        person.turn();
        let snap = person.snap.clone();
        person.panels.press(&snap);
        person.turn();
        person.panels.release();
        person.panels.hover(None);
        person.turns(3);
    }
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.panels.history.stand_in(history_sheet::sample(40, 1_800_000_000));
    assert!(person.find(Action::VideoHistory).is_none(), "no History with no page up");
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    assert_eq!((person.panels.facts.sheet, person.panels.facts.sheet_title.as_str(), person.panels.stage.host.menu.page), (Some(Sheet::Menu), "YouTube", Page::Search));
    assert!(history_sheet::on_search(&person.panels.stage.host.menu), "History where the menu's own Back would be");
    // Pointed at, the caption names it; pressed, its page.
    let page = person.panels.all().count() - 1;
    person.panels.hover(Some((page, history_sheet::SEARCH_BUTTON.center())));
    person.turn();
    assert_eq!(person.panels.facts.pointed, Some(Action::VideoHistory), "the caption says what the icon is");
    person.panels.hover(None);
    person.turn();
    press_page_at(&mut person, history_sheet::SEARCH_BUTTON.center());
    assert_eq!(person.panels.facts.sheet, Some(Sheet::VideoHistory));
    assert!(super::panels::tab_lit(&person.panels.facts, Action::Page(Target::YouTube)), "YouTube's tab stays lit on its History");
    let h = &person.panels.facts.history;
    assert_eq!(h.count, 40);
    assert_eq!(h.rows.first().map(|r| (r.title.as_str(), r.link_only)), Some(("stream.example.invalid/live/sample-39.m3u8", true)), "the latest first, a stream by its link");
    // Played again: its link to the clipboard, for the world's player.
    heard.n4n0.lock().unwrap().clear();
    person.press(Action::HistoryCopy(0));
    person.turns(1);
    assert!(heard.n4n0.lock().unwrap().iter().any(|c| matches!(c, N4n0Command::CopyText { text } if text == "https://stream.example.invalid/live/sample-39.m3u8")), "{:?}", heard.said());
    assert_eq!(person.panels.facts.history.copied, Some(0), "the row says Copied");
    // Drop in world: hidden where the avatar lacks N4N0 / cannot drop a card, shown and drops where it can.
    let can_drop = |person: &mut Person, can: bool| {
        let mut snap = (*person.snap).clone();
        snap.n4n0.can_drop = can;
        snap.n4n0.avatar_read = true;
        snap.n4n0.prop_sync = can.then_some(1);
        person.snap = Arc::new(snap);
        person.turns(2);
    };
    can_drop(&mut person, false);
    assert!(person.find(Action::HistoryDrop(1)).is_none(), "Drop link is hidden without N4N0");
    can_drop(&mut person, true);
    person.press(Action::HistoryDrop(1));
    assert!(heard.n4n0.lock().unwrap().iter().any(|c| matches!(c, N4n0Command::Drop { link, video, .. } if link == "https://youtu.be/sample00038" && video.as_deref() == Some("sample00038"))), "{:?}", heard.said());
    // Back to YouTube by the head's Back.
    person.press(Action::Back);
    person.turns(2);
    assert_eq!((person.panels.facts.sheet, person.panels.facts.sheet_title.as_str()), (Some(Sheet::Menu), "YouTube"), "back on YouTube's search");
    // From YouTube's results: History before the search, there and back by the page's own way back, the results kept.
    person.panels.stage.host.menu.results = crate::overlay::menu_pages::sample_videos();
    person.panels.stage.host.menu.page = Page::Results;
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Results));
    assert!(!history_sheet::on_search(&person.panels.stage.host.menu));
    person.press(Action::VideoHistory);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::VideoHistory));
    let page_back = person.panels.takeover.as_ref().and_then(|p| p.items.iter().find(|i| i.look == Look::HistoryBack).map(|i| i.rect)).expect("the page's own way back to YouTube");
    press_page_at(&mut person, page_back.center());
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Results), "the page's own way back: YouTube's results, as they were");
    assert_eq!(person.panels.stage.host.menu.results.len(), crate::overlay::menu_pages::sample_videos().len());
    // Other pages have no History.
    person.press(Action::Pictures);
    person.turns(2);
    assert!(person.find(Action::VideoHistory).is_none(), "History is YouTube's alone");
}

#[test]
fn unchanged_results_stop_painting_after_the_host_update_is_captured() {
    let mut person = Person::with_a_song();
    let mut song = crate::overlay::menu_pages::sample_media();
    song.playing = false;
    person.panels.media.stand_in(crate::media::Reading { media: Some(song), volume: None, art: None });
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(120);
    person.panels.open_sheet(Sheet::Results, "YouTube", &person.snap);
    person.panels.stage.host.open(&person.snap);
    person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results;
    person.turns_until("the unchanged Results page rests", |p| {
        assert_eq!(p.panels.facts.sheet, Some(Sheet::Results), "the fixture must remain on Results");
        !p.panels.stage.host.dirty && !p.panels.stage.painter.busy() && p.panels.takeover.as_ref().is_some_and(|panel| panel.painted && !panel.dirty)
    });
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(11));
        let handed = turn_of(&mut person.panels, &person.snap, person.around, person.library);
        assert!(!handed.iter().any(|(zone, _, _)| *zone == Zone::Takeover), "unchanged result data produced another page frame");
    }
}


#[test]
fn unchanged_world_video_reuses_its_page_texture() {
    let mut person = Person::with_a_song();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(120);
    person.panels.open_sheet(Sheet::All, "", &person.snap);
    person.panels.stage.host.open(&person.snap);
    person.panels.stage.host.put_picture("abcdefghijk", egui::ColorImage::filled([64, 36], egui::Color32::RED));
    let mut snap = (*person.snap).clone();
    snap.n4n0.world_video = Some(("https://www.youtube.com/watch?v=abcdefghijk".into(), Some("test video".into()), None));
    person.snap = Arc::new(snap);
    person.turn();
    let key = "world-video abcdefghijk";
    let first = person.panels.takeover.as_ref().unwrap().pictures.get(key).unwrap().id();
    person.panels.takeover.as_mut().unwrap().dirty = true;
    person.turn();
    assert_eq!(person.panels.takeover.as_ref().unwrap().pictures.get(key).unwrap().id(), first, "unchanged video recreated its texture");
}

/// Enzo (F13, F15): nothing on the wheel, the Quick Menu or a sheet starts a recording; beside VRChat's camera, Record does. While one runs, Stop is in reach on the
/// wheel, beside the Quick Menu, on a sheet's head and at the camera; pressed, it says Stopping at once and a second press does nothing.
#[test]
fn a_recording_starts_beside_the_camera_alone_and_stops_from_anywhere() {
    use crate::state::CaptureState;
    let mut person = Person::new();
    for around in [Around::Wheel, Around::QuickMenu] {
        person.around = Some(around);
        person.turns(3);
        assert!(person.find(Action::Record).is_none(), "{around:?} offers to record");
        assert!(person.find(Action::StopRecording).is_none(), "{around:?} has a Stop with nothing to stop");
    }
    person.press(Action::Pictures);
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
    assert!(person.find(Action::Record).is_none(), "the Pictures sheet offers to record");
    person.around = None;
    person.turns(2);
    person.around = Some(Around::Camera);
    person.turns(3);
    // In a headset (batch 1206) Record is behind the timer's "…", as Enzo's drawing has none.
    if !person.panels.facts.desktop && person.find(Action::Record).is_none() {
        assert!(person.press(Action::CameraMore).clicked);
        person.turns(2);
    }
    assert!(person.find(Action::Record).is_some(), "no Record beside the camera");

    let mut snap = (*person.snap).clone();
    snap.capture.state = CaptureState::Recording;
    person.snap = Arc::new(snap);
    for around in [Around::Wheel, Around::QuickMenu, Around::Camera] {
        person.around = Some(around);
        person.turns(3);
        assert!(person.find(Action::StopRecording).is_some(), "no Stop {around:?}");
        assert!(person.find(Action::Record).is_none(), "a start in disguise {around:?}");
    }
    person.around = Some(Around::QuickMenu);
    person.turns(2);
    person.press(Action::All);
    person.turns(3);
    let head = person.panels.all().find(|p| p.zone == Zone::SheetBack).expect("a sheet's head");
    assert!(head.items.iter().any(|i| i.action == Action::StopRecording), "no Stop on the sheet's head");
    let pressed = person.press(Action::StopRecording);
    assert!(pressed.clicked);
    person.turns(2);
    assert!(person.panels.facts.rec_stopping, "it says Stopping at once");
    assert!(person.find(Action::StopRecording).is_none(), "pressed, nothing more to press");
    assert!(person.find(Action::Record).is_none());
}

/// Enzo (F16): beside the camera, an avatar with no capture kit has its two 3D pictures greyed, saying why, and a press takes none; one not known yet is not said
/// to have none.
#[test]
fn the_camera_s_3d_pictures_say_the_kit_is_missing_only_when_it_is() {
    use super::panels::camera_words;
    let mut person = Person::new();
    person.around = Some(Around::Camera);
    for (kit, missing) in [(None, false), (Some(true), false), (Some(false), true)] {
        let mut snap = (*person.snap).clone();
        snap.worn_kit = kit;
        person.snap = Arc::new(snap);
        person.turns(3);
        assert_eq!(person.panels.facts.no_kit, missing, "{kit:?}");
        assert_eq!(person.panels.facts.camera.kit, kit);
        let said = camera_words(&person.panels.facts).map(|w| w.0);
        assert_eq!(said.as_deref() == Some(orbiters_i18n::tr("This avatar has no capture kit")), missing, "{kit:?}: {said:?}");
    }
    person.press(Action::Picture(orbiters_n4n0_core::menu::PhotoMode::People));
    assert_eq!(person.panels.facts.picture_mode, None, "a greyed 3D picture took one");
}

/// Enzo (F17): the camera's QR code opens no page: it looks around the camera, with corners round its picture, and a second press stops it.
#[test]
fn the_camera_s_qr_code_looks_around_the_camera_and_opens_no_page() {
    use super::panels::CameraQr;
    let mut person = Person::new();
    person.around = Some(Around::Camera);
    person.turns(3);
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraScan), "corners with nothing looked for");
    person.press(Action::CameraQr);
    // What the camera's own scan says once it runs (camera-core).
    let mut snap = (*person.snap).clone();
    snap.camera_tools.qr = crate::controller::camera_tools::Qr::Looking;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, None, "the QR code page opened");
    assert!(person.panels.takeover.is_none());
    assert_eq!(person.panels.facts.camera.qr, CameraQr::Looking);
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraScan && p.shown), "no corners round the camera");
    person.press(Action::CameraQr);
    let mut snap = (*person.snap).clone();
    snap.camera_tools.qr = crate::controller::camera_tools::Qr::Off;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert_eq!(person.panels.facts.camera.qr, CameraQr::Off);
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraScan), "the corners stayed");
}

/// Request 18 (Enzo: "the page linked by the QR code often takes a while to load"): while the camera looks for a code in a headset an engine is started
/// ahead and the code's page opens in it; the same code read again keeps its page as it is; the camera no longer looking keeps no engine; on the desktop
/// (pages open in the browser) none is started.
#[test]
fn an_engine_waits_while_the_camera_looks_and_the_same_code_keeps_its_page() {
    use crate::controller::camera_tools::Qr;
    let mut person = Person::new();
    person.around = Some(Around::Camera);
    let set = |person: &mut Person, change: &dyn Fn(&mut Snapshot)| {
        let mut snap = (*person.snap).clone();
        change(&mut snap);
        person.snap = Arc::new(snap);
    };
    person.turns(2);
    assert!(person.panels.web_spare.is_none(), "nothing looks: no engine");
    set(&mut person, &|s| {
        s.camera_open_said = Some(true);
        s.camera_tools.qr = Qr::Looking;
        s.camera_tools.qr_generation = 1;
    });
    person.turns(2);
    assert!(person.panels.web_spare.is_some(), "an engine waits while the camera looks");
    let link = "https://linktr.ee/someone";
    set(&mut person, &|s| {
        s.camera_tools.qr = Qr::Found { url: link.into() };
        s.camera_tools.qr_generation = 2;
    });
    person.turns(2);
    assert!(person.panels.web_spare.is_none(), "the page took it");
    assert_eq!(person.panels.web.as_ref().map(|w| w.asked.as_str()), Some(link));
    // The page as the person left it (here: named), then the same code read by a new scan: kept.
    person.panels.web.as_mut().unwrap().title = "Someone's links".into();
    set(&mut person, &|s| s.camera_tools.qr = Qr::Looking);
    person.turns(2);
    assert!(person.panels.web_spare.is_some(), "looking again: an engine waits again");
    set(&mut person, &|s| {
        s.camera_tools.qr = Qr::Found { url: link.into() };
        s.camera_tools.qr_generation = 3;
    });
    person.turns(2);
    assert_eq!(person.panels.web.as_ref().map(|w| w.title.as_str()), Some("Someone's links"), "the same link keeps its page");
    // Another link opens anew.
    set(&mut person, &|s| {
        s.camera_tools.qr = Qr::Found { url: "https://orbiters.cc/w/another".into() };
        s.camera_tools.qr_generation = 4;
    });
    person.turns(2);
    assert_eq!(person.panels.web.as_ref().map(|w| (w.asked.as_str(), w.title.as_str())), Some(("https://orbiters.cc/w/another", "")));
    // Off: no engine kept.
    set(&mut person, &|s| s.camera_tools.qr = Qr::Off);
    person.turns(2);
    assert!(person.panels.web_spare.is_none());
    // On the desktop a code's page opens in the browser: no engine is started for it.
    person.panels.facts.desktop = true;
    set(&mut person, &|s| s.camera_tools.qr = Qr::Looking);
    person.turns(2);
    assert!(person.panels.web_spare.is_none(), "no engine on the desktop");
}

/// Enzo (F17): a code found beside the camera opens its page over the camera, once for that scan, with its bar; closed, it does not come back for the same code;
/// VRChat's camera closing takes it away.
#[test]
fn a_code_found_beside_the_camera_opens_its_page_over_it_once() {
    use crate::controller::camera_tools::Qr;
    let mut person = Person::new();
    person.around = Some(Around::Camera);
    let mut snap = (*person.snap).clone();
    snap.camera_open_said = Some(true);
    person.snap = Arc::new(snap);
    person.turns(3);
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraWeb), "a page with no code");
    let mut snap = (*person.snap).clone();
    snap.camera_tools.qr = Qr::Found { url: "https://orbiters.cc/w/silent-dawn".into() };
    snap.camera_tools.qr_generation = 3;
    person.snap = Arc::new(snap);
    person.turns(3);
    for zone in [Zone::CameraWeb, Zone::CameraWebBar] {
        assert!(person.panels.all().any(|p| p.zone == zone && p.shown), "no {zone:?}");
    }
    assert_eq!(person.panels.facts.camera.web.as_ref().map(|w| w.url.as_str()), Some("https://orbiters.cc/w/silent-dawn"));
    assert_eq!(person.panels.facts.sheet, None, "the QR code page opened");
    assert!(person.find(Action::WebOpen).is_some() && person.find(Action::WebClose).is_some());
    person.press(Action::WebClose);
    person.turns(3);
    assert!(person.panels.facts.camera.web.is_none(), "it did not close");
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraWeb), "it came back for the same code");
    // Another scan finds one: it opens; the camera closes: it goes.
    let mut snap = (*person.snap).clone();
    snap.camera_tools.qr_generation = 4;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert!(person.panels.facts.camera.web.is_some(), "a new scan's code did not open");
    let mut snap = (*person.snap).clone();
    snap.camera_open_said = Some(false);
    person.snap = Arc::new(snap);
    person.turns(3);
    assert!(person.panels.facts.camera.web.is_none(), "the page outlived the camera");
}

/// Enzo (batch 1209): beside the camera's locked 3D pictures, only while the avatar worn is known to have no capture kit, two tiles: the
/// demo avatar (signed in to VRChat here or not: the API or OSC, as the world notice's switch) and "Add N4N0 to my avatar", which opens
/// Orbiters' window on Unity projects with the avatar worn and says so here. Unknown or with the kit: neither, the grid as it was.
#[test]
fn the_camera_offers_the_demo_avatar_and_add_n4n0_only_without_the_kit() {
    use crate::controller::camera_tools::Demo;
    use super::panels::{camera_words, DemoSwitch};
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::Camera);
    for (kit, shown) in [(None, false), (Some(true), false), (Some(false), true)] {
        let mut snap = (*person.snap).clone();
        snap.worn_kit = kit;
        snap.vrchat.running = true;
        snap.n4n0.avatar_id = Some("avtr_worn".into());
        person.snap = Arc::new(snap);
        person.turns(3);
        assert_eq!(person.find(Action::DemoAvatar).is_some(), shown, "the demo avatar's tile, kit {kit:?}");
        assert_eq!(person.find(Action::AddKit).is_some(), shown, "Add N4N0 to my avatar, kit {kit:?}");
    }
    // Signed out of VRChat here: still offered (OSC puts it on).
    assert!(person.snap.vrchat_login.user.is_none());
    assert_eq!(person.panels.facts.camera.demo, Some(DemoSwitch::Offered));
    person.press(Action::DemoAvatar);
    assert_eq!(heard.demo.load(std::sync::atomic::Ordering::Relaxed), 1, "the demo avatar asked of VRChat");
    // While it switches: its tile says so, and a second press does nothing.
    let mut snap = (*person.snap).clone();
    snap.camera_tools.demo = Demo::Busy;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert_eq!(person.panels.facts.camera.demo, Some(DemoSwitch::Busy));
    assert!(person.find(Action::DemoAvatar).is_none(), "a second press while it switches");
    // While a recording runs it cannot be put on: the tile stays, greyed, and a press asks nothing.
    let mut snap = (*person.snap).clone();
    snap.camera_tools.demo = Demo::Idle;
    snap.capture.state = crate::state::CaptureState::Recording;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert_eq!(person.panels.facts.camera.demo, None);
    person.press(Action::DemoAvatar);
    assert_eq!(heard.demo.load(std::sync::atomic::Ordering::Relaxed), 1, "nothing asked while recording");
    let pointed = super::panels::caption(Action::DemoAvatar, &person.panels.facts).expect("pointed, it says why not");
    assert_eq!(pointed.1, orbiters_i18n::tr(super::panels::DEMO_NOT_NOW));
    // Add N4N0 to my avatar: the window's page with the avatar worn, and said here (the window is not in a headset's sight).
    let pages = heard.pages.lock().unwrap().len();
    person.press(Action::AddKit);
    assert_eq!(heard.pages.lock().unwrap()[pages..].to_vec(), vec![crate::backend::add_n4n0_page(Some("avtr_worn"))]);
    assert_eq!(camera_words(&person.panels.facts).map(|w| w.0), Some(orbiters_i18n::tr(super::panels::OPENED_ON_DESKTOP).to_string()));
}

/// Enzo (VR feedback F6): "Clicking Write a comment does nothing". A capture's page on the sheet in VR, small in its frame as he had it, its comments opened and
/// Write a comment pressed, all through the hand's pointer and the host as `vr.rs` drives them, with the world's feedback never read: the development server
/// answered 500 to every read, and Write a comment waited for that read, saying so for a few seconds in a corner of the page. A comment needs no read: signed in,
/// the keyboard opens; signed out, the button says Sign in to comment, says why beside itself when pressed, and starts signing in.
#[test]
fn write_a_comment_opens_its_keyboard_on_the_sheet_in_vr() {
    use crate::overlay::worlds::panel::{Compose, Page, Status, Target as WorldTarget};
    use orbiters_n4n0_core::feedback::FeedbackView;
    const LISTING: &str = r#"{"previews":[{"slot":0,"key":1,"id":7,"worldId":"wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd","name":"Silent Dawn","author":"Mei","uploader":"a","view":{"position":[0,1,0],"target":[0,1,1]}}]}"#;
    for (signed_in, worker) in [(true, false), (false, false), (true, true), (false, true)] {
        let (mut person, heard) = Person::heard();
        person.panels.stage.async_pages = worker;
        let mut snap = (*person.snap).clone();
        snap.n4n0.feedback = FeedbackView { signed_in, ..Default::default() };
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Worlds);
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Worlds));
        let entry = crate::overlay::worlds::catalog::parse(LISTING).unwrap().remove(0);
        // Listed, as a capture shown around the person is (verify2-r15 blocker 1: one the listing does not have shows nowhere).
        person.panels.stage.worlds.as_ref().unwrap().listing_for_test(vec![entry.clone()]);
        person.panels.stage.worlds.as_mut().unwrap().pick_for_test(entry);
        let docked = Status { headset: true, small: true, small_docked: true, shown: true, current: Some(7), ..Default::default() };
        let _ = person.panels.world_relay(docked.clone());
        person.turns(2);
        let page = |person: &Person| person.panels.stage.worlds.as_ref().unwrap().page_for_test();
        person.press_world(WorldTarget::Comments, &docked);
        assert_eq!(page(&person), Page::Comments, "signed in {signed_in}: its comments");
        person.press_world(WorldTarget::WriteComment, &docked);
        if signed_in {
            assert_eq!(page(&person), Page::Compose(Compose::Comment), "the keyboard, though the world's feedback was never read");
            assert!(person.panels.stage.worlds.as_ref().unwrap().typing(), "the computer's keys type there too");
            // Physical keys and a laser key arrive while older pictures may still be pending.
            let worlds = person.panels.stage.worlds.as_mut().unwrap();
            worlds.keys(&[]);
            worlds.keys(&[(1, orbiters_n4n0_core::menu::KeyInput::Text("hello".into()))]);
            person.press_world(WorldTarget::Space, &docked);
            person.press_world(WorldTarget::Key('a'), &docked);
            assert_eq!(person.panels.stage.worlds.as_ref().unwrap().draft_for_test(), "hello a");

        } else {
            assert_eq!(page(&person), Page::Comments, "nothing to write as, yet");
            assert!(person.panels.stage.worlds.as_ref().unwrap().target_for_test(WorldTarget::WriteComment).is_some(), "the way to sign in stays there");
            assert_eq!(heard.sign_ins.load(std::sync::atomic::Ordering::Relaxed), 1, "and the press started signing in");
        }
    }
}

#[test]
fn public_avatar_favorite_presses_add_to_the_named_list_then_remove() {
    use crate::controller::public_avatars::{Command, FavoriteGroup};
    use crate::public_avatars::{sample, Checked, Kind, Load, Section, Staged};
    use orbiters_core::vrchat_api::AvatarFavorite;
    let (mut person, heard) = Person::heard();
    let user = "usr_00000000-0000-4000-8000-000000000009";
    let snap = Arc::make_mut(&mut person.snap);
    snap.vrchat_login.allowed = true;
    snap.vrchat_login.user = serde_json::from_value(serde_json::json!({"id": user, "displayName": "SampleMember"})).ok();
    let fav = &mut snap.public_avatars.favorites;
    fav.user = Some(user.into());
    fav.read = true;
    fav.per_group = 5;
    fav.groups = ["Party", "Weekend"].into_iter().enumerate()
        .map(|(i, name)| FavoriteGroup { tag: format!("avatars{i}"), name: name.into(), usable: true }).collect();
    let avatars = sample(&["A", "B"], 0);
    let id = avatars[0].id.clone();
    let featured = Section { kind: Kind::Featured, avatars, load: Load::Ready { more: false }, note: None };
    person.panels.avatars.stand_in(Staged { featured: Some(featured), selected: Some((id.clone(), Checked::Unknown)), ..Staged::default() });
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns(2);
    person.press(Action::PublicAvatars);
    person.turns(3);
    person.press(Action::PublicAvatarFavorites);
    person.press(Action::PublicAvatarFavorite(1));
    assert!(matches!(heard.avatars.lock().unwrap().last(), Some(Command::Favorite { avatar, group: Some(tag), on: true, .. }) if avatar == &id && tag == "avatars1"));
    Arc::make_mut(&mut person.snap).public_avatars.favorites.avatars.push(AvatarFavorite { id: "fav".into(), avatar: id.clone(), group: "avatars1".into() });
    person.turns(3);
    person.press(Action::PublicAvatarFavorites);
    person.press(Action::PublicAvatarFavorite(0));
    assert!(matches!(heard.avatars.lock().unwrap().last(), Some(Command::Favorite { avatar, group: None, on: false, .. }) if avatar == &id));
}

#[test]
fn friend_world_opens_without_a_capture_or_invite_and_returns_to_the_friend() {
    use crate::overlay::worlds::panel::Page;
    use orbiters_core::launcher::{Friend, LauncherState, Place, Presence, Source, Whereabouts};
    use super::panels::{share_sheet::person_key, social_sheet::{SocialKey, TITLE}};
    let id = "usr_00000000-0000-4000-8000-000000000001";
    let world = "wrld_00000000-0000-4000-8000-000000000002";
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    let mut launcher = LauncherState { source: Source::SignedIn { user_id: "usr_00000000-0000-4000-8000-0000000000ff".into(), name: "Me".into() }, ..Default::default() };
    let place = Place { world_id: world.into(), world_name: "World".into(), world_picture: String::new(), instance_id: "12345".into(), access: orbiters_core::vrchat_api::InstanceAccess::Public, region: String::new() };
    launcher.friends.push(Friend { id: id.into(), name: "Friend".into(), presence: Presence::InGame, whereabouts: Whereabouts::World(place), ..Default::default() });
    orbiters_core::launcher_feed::regroup(&mut launcher, &[]);
    Arc::make_mut(&mut person.snap).launcher.set(launcher);
    person.turns(3);
    person.panels.open_sheet(Sheet::Social, TITLE, &person.snap);
    let key = person_key(id);
    person.panels.social.open = SocialKey::Person(key);
    person.turns(3);
    person.panels.stage.worlds.as_ref().unwrap().listing_for_test(Vec::new());
    person.press(Action::SocialWorld(key, person_key(world)));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Worlds));
    assert_eq!(person.panels.stage.worlds.as_ref().unwrap().shown_world_for_test(), Some((Page::Detail, world.into(), false)));
    assert!(person.panels.invited.is_none() && !person.panels.stage.host.menu.invite_waiting);
    person.press(Action::Back);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social));
    assert_eq!(person.panels.social.open, SocialKey::Person(key));
}

/// Enzo (VR feedback F10): "world info from the previous-instance rows". A row of Instances opens its world's page on the 3D worlds sheet, a world with a 3D
/// capture as its capture's page and one without as its world's; opening it invites nobody; Back comes to Instances where it was scrolled to; its invite chips
/// still invite.
#[test]
fn a_previous_instance_opens_its_world_s_page_and_back_comes_to_where_it_was() {
    use crate::overlay::worlds::panel::Page;
    use orbiters_n4n0_core::menu::InstanceRow;
    // The second world has a 3D capture on Orbiters.
    let world = |i: usize| format!("wrld_00000000-0000-4000-8000-{i:012}");
    // The world the scrolled list shows first has a 3D capture on Orbiters.
    let listing = |n: usize| {
        format!(r#"{{"previews":[{{"slot":0,"key":1,"id":7,"worldId":"{}","name":"World","author":"Mei","uploader":"a","view":{{"position":[0,1,0],"target":[0,1,1]}}}}]}}"#, world(n))
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    let rows: Vec<InstanceRow> = (0..12).map(|i| InstanceRow { location: format!("{}:1234{i}~region(eu)", world(i)), world: format!("World {i}"), at: now - i as u64 * 3600 }).collect();
    for capture in [false, true] {
        // These instances, whatever this computer's history has (opening Instances reads it).
        person.panels.stage.host.menu.set_instances(rows.clone(), true, "");
        person.turns(2);
        assert_eq!(person.panels.facts.worlds_visited.len(), 12);
        // Scrolled down by the wheel, as a person reading the list is, and come to rest (a list still gliding takes a press for a drag).
        if capture {
            person.panels.wheel(-2.0);
            person.turns_until("the list at rest", |p| (p.panels.facts.gallery_scroll - p.panels.gallery_to).abs() < 0.01 && p.panels.throw == 0.0);
            person.turns(2);
        }
        let scroll = person.panels.gallery_to;
        assert!(!capture || scroll > 0.0, "{scroll}");
        // The first row wholly in sight (past the list's head).
        let n = (0..12).find(|&i| person.find(Action::WorldInfo(i)).is_some_and(|(_, at)| at.y > 120.0)).expect("a row in sight");
        let listed = if capture { vec![crate::overlay::worlds::catalog::parse(&listing(n)).unwrap().remove(0)] } else { Vec::new() };
        person.panels.stage.worlds.as_ref().expect("the worlds' panel").listing_for_test(listed);
        person.press(Action::WorldInfo(n));
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Worlds), "world {n}: its page");
        let shown = person.panels.stage.worlds.as_ref().unwrap().shown_world_for_test();
        assert_eq!(shown, Some((Page::Detail, world(n), capture)), "world {n}");
        assert!(person.panels.invited.is_none() && !person.panels.stage.host.menu.invite_waiting, "world {n}: nobody invited");
        // Back: Instances, as far down as it was, at once (before this computer's history replaces the rows).
        let back = person.find(Action::Back).expect("the sheet's Back");
        person.panels.hover(Some(back));
        person.turn();
        let snap = person.snap.clone();
        person.panels.press(&snap);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances), "world {n}: back where it was opened from");
        assert_eq!(person.panels.gallery_to, scroll, "world {n}: as far down as it was");
        person.panels.release();
        person.panels.hover(None);
        person.turn();
    }
    person.panels.stage.host.menu.set_instances(rows.clone(), true, "");
    person.turns(2);
    // The chips still invite.
    let shown = (0..12).find(|&i| person.find(Action::Invite(i, 0)).is_some_and(|(_, at)| at.y > 120.0)).expect("an invite in sight");
    person.press(Action::Invite(shown, 0));
    assert!(person.panels.invited.is_some(), "an invite asked for");
}

/// Enzo (VR feedback F3): with no N4N0 link card on the avatar, Drop link is greyed, says why when pointed at, and a press never marks the link copied when
/// the clipboard never had it. Batch 1129 D: greyed only once the avatar worn is known (looked at since it loaded): before, it is as it is and says what it
/// waits for (the last avatar's N4N0 never stands for this one); greyed, its press opens the way to add N4N0 (Unity projects in the window).
#[test]
fn drop_link_without_the_avatar_s_card_says_why_and_does_nothing() {
    use crate::overlay::menu_pages::sample_media;
    let (mut person, heard) = Person::heard();
    let media = Arc::new(crate::media::Watcher::new(|| Box::new(orbiters_n4n0::media::NoMedia)));
    let mut playing = sample_media();
    playing.video = Some("dQw4w9WgXcQ".into());
    media.stand_in(crate::media::Reading { media: Some(playing), volume: None, art: None });
    person.panels.stage = super::Stage::new([1, 1], false, &media);
    person.panels.media = media;
    let cases = [
        (None, None, false, false, None),
        // Just loaded, not looked at yet: Drop link is hidden.
        (Some("avtr_x"), Some(8), false, false, None),
        // Known without N4N0: Drop link is hidden completely (batch 1219, Item 5).
        (Some("avtr_x"), None, true, false, None),
        // Old N4N0 without link card: Drop link is visible and greyed.
        (Some("avtr_x"), Some(8), true, true, Some("no link card")),
    ];
    for (avatar, prop, read, visible, says) in cases {
        let mut snap = (*person.snap).clone();
        snap.n4n0.avatar_id = avatar.map(String::from);
        snap.n4n0.prop_sync = prop;
        snap.n4n0.avatar_read = read;
        snap.n4n0.can_drop = false;
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        if person.panels.facts.sheet != Some(Sheet::All) {
            person.press(Action::All);
            person.turns(3);
        }
        let drop = Action::PlayingLink(Target::DropPlaying);
        assert!(person.find(Action::PlayingLink(Target::CopyPlaying)).is_some(), "Copy link stays");
        if !visible {
            assert!(person.find(drop).is_none(), "Drop link hidden when avatar lacks N4N0 ({avatar:?}, {prop:?}, {read})");
            continue;
        }
        let says = says.unwrap();
        let at = person.find(drop).expect("Drop link is there, greyed");
        person.panels.hover(Some(at));
        person.turn();
        assert_eq!(person.panels.facts.pointed, Some(drop));
        let (_, why) = super::panels::caption(drop, &person.panels.facts).unwrap();
        assert!(why.contains(says), "{why}");
        assert!(person.panels.facts.drop_why.greyed(), "{says}");
        let pages = heard.pages.lock().unwrap().len();
        person.press(drop);
        person.turns(2);
        assert_eq!(person.panels.stage.host.menu.copied, None, "{says}: nothing marked copied");
        let opened = heard.pages.lock().unwrap()[pages..].to_vec();
        assert_eq!(opened, vec!["projects".to_string()], "{says}: greyed, the way to add N4N0 opens");
    }
}

/// Batch 1129 D: the Instances sheet's worlds have a star with a VRChat account here (none without): opening the sheet reads the account's favorites;
/// pointed at, each says which. Batch 1206 (Enzo: "Clicking on the favorite button here puts it in a random favourite list. I would like it to let the
/// choice to the user"): a star pressed changes nothing by itself: it shows the account's lists, with how full each is, a full one doing nothing; the one
/// chosen gets the world. A filled star shows its list and the way out. Back, or the page around, puts the list away. What a press did is said in the
/// sheet's head.
#[test]
fn a_previous_instance_s_world_is_put_in_the_favorites_and_taken_out() {
    use crate::controller::world_favorites::{Said, Status};
    use orbiters_core::vrchat_api::WorldFavorite;
    const A: &str = "wrld_00000000-0000-4000-8000-00000000000a";
    const B: &str = "wrld_00000000-0000-4000-8000-00000000000b";
    let rows = [(A, "Lantern Garden"), (B, "Paper Harbor")].map(|(w, name)| orbiters_n4n0_core::menu::InstanceRow { location: format!("{w}:1~region(eu)"), world: name.into(), at: 1_700_000_000 });
    let favorites = |snap: &mut Snapshot, signed_in: bool| {
        snap.vrchat_login.allowed = signed_in;
        snap.vrchat_login.user = signed_in.then(|| orbiters_core::vrchat_api::User { id: "usr_me".into(), ..Default::default() });
        snap.world_favorites = Status {
            user: Some("usr_me".into()),
            groups: vec![("worlds1".into(), "Cozy".into()), ("worlds2".into(), "Packed".into()), ("worlds3".into(), "Games".into())],
            worlds: std::iter::once(WorldFavorite { id: "fvrt_1".into(), world: B.into(), group: "worlds1".into() })
                .chain((0..orbiters_core::vrchat_api::WORLD_GROUP_MOST).map(|n| WorldFavorite { id: format!("fvrt_p{n}"), world: format!("wrld_00000000-0000-4000-8000-{n:012}"), group: "worlds2".into() }))
                .collect(),
            read: true,
            ..Default::default()
        };
    };
    for signed_in in [false, true] {
        let (mut person, heard) = Person::heard();
        let snap = Arc::make_mut(&mut person.snap);
        favorites(snap, signed_in);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Page(Target::Instances));
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
        // These instances, whatever this computer's history has (opening Instances reads it).
        person.panels.stage.host.menu.set_instances(rows.to_vec(), true, "");
        person.turns(3);
        assert!(heard.favorites.lock().unwrap().iter().any(|f| f == "read"), "opening it reads the favorites");
        let stars: Vec<_> = person.panels.facts.worlds_visited.iter().map(|v| v.star.clone()).collect();
        if !signed_in {
            assert!(stars.iter().all(|s| *s == super::panels::VisitStar::None), "no VRChat account: no star");
            assert!(person.find(Action::Favorite(0)).is_none());
            continue;
        }
        assert_eq!(stars, [super::panels::VisitStar::Off, super::panels::VisitStar::On("Cozy".into())]);
        let a = person.panels.facts.worlds_visited.iter().position(|v| v.world_id == A).unwrap();
        let b = person.panels.facts.worlds_visited.iter().position(|v| v.world_id == B).unwrap();
        let (title, _) = super::panels::caption(Action::Favorite(b), &person.panels.facts).unwrap();
        assert!(title.contains("Cozy"), "{title}");
        let asked = |heard: &Heard| heard.favorites.lock().unwrap().iter().filter(|f| *f != "read").cloned().collect::<Vec<_>>();
        person.press(Action::Favorite(a));
        assert!(asked(&heard).is_empty(), "the star alone puts it nowhere");
        assert_eq!(person.panels.facts.favorite_choosing, Some(a));
        let lists: Vec<(String, usize, bool)> = person.panels.facts.favorite_lists.iter().map(|l| (l.name.clone(), l.held, l.full())).collect();
        assert_eq!(lists, [("Cozy".to_string(), 1, false), ("Packed".to_string(), orbiters_core::vrchat_api::WORLD_GROUP_MOST, true), ("Games".to_string(), 0, false)]);
        for n in 0..3 {
            assert!(person.find(Action::FavoriteList(n)).is_some(), "list {n} is on the page");
        }
        assert!(person.find(Action::FavoriteRemove).is_none(), "nothing to take it out of");
        // Laid on the page, whole, beside its star, every list apart.
        let laid = super::panels::sheet_items(Sheet::Instances, &person.panels.facts);
        let card = laid.iter().find(|i| i.look == super::panels::Look::FavoriteCard).expect("its card").rect;
        assert!(egui::Rect::from_min_size(egui::pos2(0.0, 40.0), egui::vec2(1024.0, 536.0)).contains_rect(card), "{card:?} inside the page under its head");
        let rows: Vec<egui::Rect> = laid.iter().filter(|i| matches!(i.action, Action::FavoriteList(_))).map(|i| i.rect).collect();
        assert!(rows.iter().all(|r| card.contains_rect(*r)) && rows.windows(2).all(|w| w[0].bottom() < w[1].top()), "{rows:?} in {card:?}");
        let (title, says) = super::panels::caption(Action::FavoriteList(1), &person.panels.facts).unwrap();
        assert!(title == "Packed" && says.contains("full"), "{title}: {says}");
        // A full one does nothing, and the list stays.
        person.press(Action::FavoriteList(1));
        assert!(asked(&heard).is_empty(), "a full list takes nothing");
        assert_eq!(person.panels.facts.favorite_choosing, Some(a));
        // Back puts it away, and the page stays.
        person.press(Action::Back);
        assert_eq!((person.panels.facts.sheet, person.panels.facts.favorite_choosing), (Some(Sheet::Instances), None), "Back puts the list away first");
        person.press(Action::Favorite(a));
        person.press(Action::FavoriteList(2));
        assert_eq!(asked(&heard), [format!("add {A} Some(\"worlds3\")")], "in the list chosen");
        assert_eq!(person.panels.facts.favorite_choosing, None, "and the list goes");
        // A favorite's star: which list it is in, and the way out.
        person.press(Action::Favorite(b));
        assert!(person.find(Action::FavoriteList(0)).is_none() && person.find(Action::FavoriteRemove).is_some());
        let (title, _) = super::panels::caption(Action::FavoriteRemove, &person.panels.facts).unwrap();
        assert!(!title.is_empty());
        person.press(Action::FavoriteRemove);
        assert_eq!(asked(&heard), [format!("add {A} Some(\"worlds3\")"), format!("remove {B} None")]);
        // The page around it puts it away and presses nothing under it.
        person.press(Action::Favorite(a));
        let page = person.panels.all().count() - 1;
        person.panels.hover(Some((page, egui::pos2(40.0, 560.0))));
        person.turn();
        person.panels.press(&person.snap.clone());
        person.turn();
        person.panels.release();
        person.turn();
        person.panels.hover(None);
        person.turns(2);
        assert_eq!(person.panels.facts.favorite_choosing, None, "pressed beside it, the list goes");
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances), "and nothing under it is pressed");
        assert_eq!(asked(&heard).len(), 2);
        // What the press did comes back from the service: said on the sheet.
        Arc::make_mut(&mut person.snap).world_favorites.said = Some(Said { id: 7, world: A.into(), words: "Added to Cozy".into(), failed: false });
        person.turns(3);
        assert_eq!(person.panels.stage.host.menu.notice.as_deref(), Some("Added to Cozy"));
    }
}

/// REQUEST20 6: the assistant asked for a page: it opens here once, as its own press opens it; one the panels were not up for
/// waits for them; a page of the window is the window's; the request standing when the panels started is an old one.
#[test]
fn the_assistant_opens_the_page_it_asked_for_once() {
    use orbiters_n4n0::{AssistantView, OpenAsk};
    use orbiters_n4n0_core::intents::Page;
    let ask = |person: &mut Person, id: u32, page: Page| {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.assistant = AssistantView { open: Some(OpenAsk { id, page, world: None }), ..Default::default() }.into();
    };
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    ask(&mut person, 1, Page::Translation);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Translate), "by Translation's own press");
    // Once: closed by the person, it stays closed.
    person.panels.close_sheet();
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, None);
    ask(&mut person, 2, Page::MenuSettings);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Settings));
    // The window's page: not these panels'.
    ask(&mut person, 3, Page::AppSettings);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Settings));
    // Asked while VRChat's menu is closed: it opens when the menu comes.
    person.panels.close_sheet();
    person.around = None;
    person.turns(2);
    ask(&mut person, 4, Page::Instances);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    drop(person);
    // Panels started with a request already standing: it was for whoever was there then.
    let mut late = Person::new();
    ask(&mut late, 9, Page::Translation);
    late.around = Some(Around::QuickMenu);
    late.turns(3);
    assert_eq!(late.panels.facts.sheet, None);
}

#[test]
fn ask_streamed_snapshot_marks_the_page_for_repaint() {
    use orbiters_n4n0::status::{N4n0Line, N4n0Who};
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(40);
    person.panels.facts.sheet = Some(Sheet::Social);
    for words in ["It is", "It is sunny", "It is sunny and warm."] {
        let snap = Arc::make_mut(&mut person.snap);
        snap.n4n0.lines = vec![N4n0Line { who: N4n0Who::N4n0, text: words.into(), at_ms: 0, streaming: true, refs: Vec::new() }].into();
        for panel in &mut person.panels.list { panel.dirty = false; }
        person.panels.follow(&person.snap, 0);
        assert!(person.panels.list.iter().any(|p| p.dirty), "each intermediate snapshot repaints");
        assert_eq!(person.panels.facts.talk_lines.last().unwrap().1, words);
    }
}

/// REQUEST18 3: "Share 3D capture" under the wing is there while the service offers a capture of this world (none of its
/// captures public), and never while a recording runs. Its first press only asks (publishing is the person's decision, as
/// "Share publicly" beside the camera asks the first time); Cancel puts the question away with nothing sent; Yes asks the
/// explorer to share that capture, the question answered. Asked before, one press shares. No capture offered: no tile.
#[test]
fn share_3d_capture_asks_first_then_shares_through_the_explorer() {
    use super::panels::share_here::TileState;
    use crate::controller::explorer::{offer_id, Command, ShareHere};
    let (mut person, heard) = Person::heard();
    let key = "C:/Sessions/2026-11-20_10-00-00".to_string();
    let id = offer_id(&key);
    let set = |person: &mut Person, heard: &Heard, change: &dyn Fn(&mut Snapshot)| {
        change(Arc::make_mut(&mut person.snap));
        *heard.shown.lock().unwrap() = Some(person.snap.clone());
        person.turns(2);
    };
    set(&mut person, &heard, &|snap| {
        snap.explorer.share_here = Some(ShareHere { key: key.clone(), world_id: "wrld_sample".into(), world_name: "Sample world".into(), last: None });
        snap.settings.explorer.public_confirmed = false;
    });
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    let tile = |person: &Person| person.panels.list.iter().any(|p| p.zone == Zone::QmShare);
    let state = |person: &Person| person.panels.facts.share_here.as_ref().map(|t| t.state.clone());
    let sent = |heard: &Heard| heard.explorer.lock().unwrap().clone();
    assert!(tile(&person), "offered: the tile is under the wing");
    person.press(Action::ShareHere(id));
    assert_eq!(state(&person), Some(TileState::Asking));
    assert!(sent(&heard).is_empty(), "the first press asks: nothing is shared");
    person.press(Action::ShareHereNo);
    assert_eq!(state(&person), Some(TileState::Ready));
    assert!(sent(&heard).is_empty(), "put away: nothing is shared");
    person.press(Action::ShareHere(id));
    person.press(Action::ShareHereYes(id));
    assert_eq!(sent(&heard), [Command::ShareCapture { key: key.clone(), confirmed: true }], "yes: shared, the question answered");
    // Asked once already: one press shares.
    set(&mut person, &heard, &|snap| snap.settings.explorer.public_confirmed = true);
    person.press(Action::ShareHere(id));
    assert_eq!(sent(&heard).last(), Some(&Command::ShareCapture { key: key.clone(), confirmed: false }));
    // While a recording runs: not there (Stop is in its place).
    set(&mut person, &heard, &|snap| snap.capture.state = crate::state::CaptureState::Recording);
    assert!(!tile(&person), "not while recording");
    set(&mut person, &heard, &|snap| snap.capture.state = crate::state::CaptureState::Idle);
    assert!(tile(&person));
    // Nothing offered (no capture here, or one public already): gone.
    set(&mut person, &heard, &|snap| snap.explorer.share_here = None);
    assert!(!tile(&person), "no capture to offer: no tile");
}

/// A backend that keeps what the menus asked of it (N4N0's commands, sign-ins), and is otherwise the screenshots' still one.
#[derive(Default)]
struct Heard {
    n4n0: std::sync::Mutex<Vec<crate::ipc::N4n0Command>>,
    sign_ins: std::sync::atomic::AtomicUsize,
    boosters: std::sync::Mutex<Vec<String>>,
    /// What the camera's tools asked of the service: `record`, `qr on`, `qr off`.
    camera: std::sync::Mutex<Vec<String>>,
    /// The settings' changes asked for, in order.
    patches: std::sync::Mutex<Vec<serde_json::Value>>,
    /// What the explorer was asked (shares), in order; the service's snapshot as it says it, when a test sets one.
    explorer: std::sync::Mutex<Vec<crate::controller::explorer::Command>>,
    shown: std::sync::Mutex<Option<Arc<Snapshot>>>,
    /// Home's actions and the avatars asked for (the cards of N4N0's answers).
    launched: std::sync::Mutex<Vec<orbiters_core::launcher::Action>>,
    worn: std::sync::Mutex<Vec<(String, String)>>,
    /// The window's pages asked for, and the world favorites' reads and presses (batch 1129 D), in order.
    pages: std::sync::Mutex<Vec<String>>,
    favorites: std::sync::Mutex<Vec<String>>,
    avatars: std::sync::Mutex<Vec<crate::ipc::PublicAvatarsCommand>>,
    /// The demo avatar asked of VRChat (batch 1209).
    demo: std::sync::atomic::AtomicUsize,
    /// The videos asked for and stopped, in order.
    videos: std::sync::Mutex<Vec<String>>,
}

impl Heard {
    fn said(&self) -> Vec<String> {
        self.n4n0.lock().unwrap().iter().map(|c| format!("{c:?}")).collect()
    }
}

impl crate::backend::Backend for Heard {
    fn n4n0(&self, command: crate::ipc::N4n0Command) {
        self.n4n0.lock().unwrap().push(command);
    }
    fn launcher(&self, action: orbiters_core::launcher::Action) -> bool {
        self.launched.lock().unwrap().push(action);
        true
    }
    fn wear_avatar(&self, account: String, avatar: String) {
        self.worn.lock().unwrap().push((account, avatar));
    }
    fn sign_in(&self) {
        self.sign_ins.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn booster(&self, command: crate::booster::Command) {
        self.boosters.lock().unwrap().push(format!("{command:?}"));
    }
    fn explorer(&self, command: crate::controller::explorer::Command) {
        self.explorer.lock().unwrap().push(command);
    }
    fn show_page(&self, page: &str) {
        self.pages.lock().unwrap().push(page.into());
    }
    fn switch_demo_avatar(&self) {
        self.demo.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn public_avatars(&self, command: crate::ipc::PublicAvatarsCommand) {
        self.avatars.lock().unwrap().push(command);
    }
    fn world_favorites_read(&self) {
        self.favorites.lock().unwrap().push("read".into());
    }
    fn world_favorite(&self, _: &str, world: &str, group: Option<&str>, on: bool) {
        self.favorites.lock().unwrap().push(format!("{} {world} {group:?}", if on { "add" } else { "remove" }));
    }
    fn view(&self) -> Arc<Snapshot> {
        self.shown.lock().unwrap().clone().unwrap_or_else(|| Arc::new(crate::state::Snapshot::new(Settings::default())))
    }
    fn take_notices(&self) -> Vec<crate::controller::Notice> {
        Vec::new()
    }
    fn library_version(&self) -> u64 {
        0
    }
    fn attach(&self, _ctx: &egui::Context) {}
    fn start_video(&self, _: bool, _: bool) {
        self.videos.lock().unwrap().push("camera".into());
    }
    fn view_video(&self, _: bool) {
        self.videos.lock().unwrap().push("first person".into());
    }
    fn stop_video(&self, session: u64) {
        self.videos.lock().unwrap().push(format!("stop {session}"));
    }
    fn start_camera_recording(&self) {
        self.camera.lock().unwrap().push("record".into());
    }
    fn camera_qr(&self, active: bool) {
        self.camera.lock().unwrap().push(if active { "qr on" } else { "qr off" }.into());
    }
    fn camera_picture_take(&self) {
        self.camera.lock().unwrap().push("picture".into());
    }
    fn camera_links(&self, active: bool) {
        self.camera.lock().unwrap().push(if active { "links on" } else { "links off" }.into());
    }
    fn camera_link_open(&self, url: String) {
        self.camera.lock().unwrap().push(format!("open {url}"));
    }
    fn camera_picture_keep(&self, id: u64) {
        self.camera.lock().unwrap().push(format!("keep {id}"));
    }
    fn start_capture(&self) {}
    fn stop_capture(&self) {}
    fn pause_capture(&self, _paused: bool) {}
    fn start_test_capture(&self) {}
    fn import_raw_capture(&self, _dir: std::path::PathBuf) {}
    fn patch_settings(&self, patch: serde_json::Value) {
        self.patches.lock().unwrap().push(patch);
    }
    fn trash_session(&self, _dir: std::path::PathBuf) {}
    fn clean_up(&self, _trim: Vec<std::path::PathBuf>, _delete: Vec<std::path::PathBuf>) {}
    fn reconstruct(&self, _dir: std::path::PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: std::path::PathBuf) {}
    fn send_to_mixer(&self, _dir: std::path::PathBuf, _title: String) {}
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
    fn frames(&self, _chunk: crate::state::FrameChunk) {}
    fn headset(&self, _in_use: bool) {}
    fn walk_boost(&self, _strength: f32) {}
    fn osc_reconnect(&self) {}
    fn updates(&self, _action: crate::ipc::UpdateAction) {}
    fn quit(&self) {}
}

/// Enzo (VR feedback F23, F24): Ask "does not update live while I talk" and "should say I must sign in before I can speak"; listening "automatic by default on
/// entering the page, until I press the talk button myself". Through the hand and the host: entering asks for the page's hands-free listening and leaving lets it
/// go; signed out, the button says so before a word and a press signs in, never listens; hands-free waits for the person, shows what it hears as it hears it,
/// and the person's own press takes over by the button; a stopped microphone is tried again with a press.
#[test]
fn ask_listens_by_itself_says_what_it_hears_and_asks_for_a_sign_in_first() {
    use orbiters_n4n0::status::{ProvisionalSpeech, VoiceReadiness};
    use super::panels::TalkNow;
    let (mut person, heard) = Person::heard();
    let set = |person: &mut Person, change: &dyn Fn(&mut crate::state::Snapshot)| {
        let mut snap = (*person.snap).clone();
        snap.settings.n4n0.enabled = true;
        change(&mut snap);
        person.snap = Arc::new(snap);
        person.turns(2);
    };
    set(&mut person, &|s| s.n4n0.voice.readiness = VoiceReadiness::SignIn);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Talk);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social));
    assert!(heard.said().iter().any(|c| c.contains("AskPage") && c.contains("true")), "entering asks for the page's listening: {:?}", heard.said());
    // Signed out: said before a word, and the press is the way to sign in.
    assert_eq!(person.panels.facts.talk, TalkNow::SignIn);
    let before = heard.said().len();
    person.press(Action::TalkToggle);
    assert_eq!(heard.sign_ins.load(std::sync::atomic::Ordering::Relaxed), 1, "the browser opens to sign in");
    assert!(!heard.said()[before..].iter().any(|c| c.contains("AskTalk")), "nothing listened to");
    // Signed in, hands-free: waiting for the person, then what it hears as it hears it.
    set(&mut person, &|s| {
        s.n4n0.voice.readiness = VoiceReadiness::Ready;
        s.n4n0.voice.ask_open = true;
        s.n4n0.voice.automatic = true;
        s.n4n0.listening = true;
    });
    // Asked to listen is not listening yet, and says what it waits for (batch 1235).
    assert_eq!(person.panels.facts.talk, TalkNow::GettingReady(super::STARTING_TO_HEAR));
    set(&mut person, &|s| s.n4n0.voice.running = true);
    assert_eq!(person.panels.facts.talk, TalkNow::GettingReady(super::OPENING_MICROPHONE));
    // Open, and nothing at all comes from it: said, with the microphone's name.
    set(&mut person, &|s| {
        s.n4n0.voice.mic = Some("Made-up microphone".into());
        s.n4n0.voice.silent = Some("Made-up microphone".into());
    });
    assert_eq!(person.panels.facts.talk, TalkNow::Silent);
    assert_eq!(person.panels.facts.talk_mic, "Made-up microphone");
    assert!(person.find(Action::TalkMic).is_some(), "with the way to another");
    set(&mut person, &|s| s.n4n0.voice.silent = None);
    assert_eq!(person.panels.facts.talk, TalkNow::Waiting);
    assert!(!person.find(Action::TalkMic).is_some());
    assert!(person.panels.facts.talk_auto, "the mode shows");
    for words in ["what's", "what's the weather", "what's the weather in Paris"] {
        set(&mut person, &|s| {
            s.n4n0.voice.speech = true;
            s.n4n0.voice.level = 0.4;
            s.n4n0.voice.provisional = Some(ProvisionalSpeech { listen: 3, text: words.into() });
        });
        assert!(matches!(person.panels.facts.talk, TalkNow::Listening(_)));
        assert_eq!(person.panels.facts.talk_heard.as_deref(), Some(words), "the words so far, replaced");
        assert!(person.panels.facts.talk_lines.is_empty(), "and not in the conversation until said");
    }
    // The person's own press: by the button.
    let before = heard.said().len();
    person.press(Action::TalkToggle);
    assert!(heard.said()[before..].iter().any(|c| c.contains("AskTalk") && c.contains("true")), "{:?}", &heard.said()[before..]);
    // A stopped microphone: a press tries again.
    set(&mut person, &|s| s.n4n0.voice.readiness = VoiceReadiness::MicrophoneProblem);
    assert_eq!(person.panels.facts.talk, TalkNow::Failed);
    let before = heard.said().len();
    person.press(Action::TalkToggle);
    assert!(heard.said()[before..].iter().any(|c| c.contains("AskRetry")), "{:?}", &heard.said()[before..]);
    // Leaving lets the microphone go.
    let before = heard.said().len();
    person.press(Action::All);
    person.turns(2);
    assert!(heard.said()[before..].iter().any(|c| c.contains("AskPage") && c.contains("false")), "{:?}", &heard.said()[before..]);
}

/// Verify2-r21 B1 (the overlay): Yes pressed on the picture that shows question 7, for member 3, with question 8 and member
/// 4's state already here and not painted yet: the answer is question 7's and member 3's, on the painter's thread and
/// without it, pressed at once or run on the next turn.
#[test]
fn an_answer_on_the_ask_page_is_for_the_question_its_picture_shows() {
    use orbiters_n4n0::status::{N4n0Confirmation, VoiceReadiness, LOCAL_APPROVAL};
    let question = |n: u64| N4n0Confirmation { id: format!("n4n0-{n}"), title: String::new(), summary: format!("N4N0 will do this if you say yes: {n}."), approve_url: format!("{LOCAL_APPROVAL}{n}") };
    for worker in [false, true] {
        let (mut person, heard) = Person::heard();
        person.panels.stage.async_pages = worker;
        let mut snap = (*person.snap).clone();
        snap.settings.n4n0.enabled = true;
        snap.n4n0.voice.readiness = VoiceReadiness::Ready;
        snap.n4n0.account_epoch = 3;
        snap.n4n0.confirmations = vec![question(7)];
        person.snap = Arc::new(snap.clone());
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Talk);
        person.turns_until("the question on the page", |p| p.find(Action::AskAnswer(true)).is_some());
        for _ in 0..20 {
            person.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        let (part, at) = person.find(Action::AskAnswer(true)).unwrap();
        person.panels.hover(Some((part, at)));
        person.turn();
        // The newer state is here; its picture is not.
        snap.n4n0.confirmations = vec![question(8)];
        snap.n4n0.account_epoch = 4;
        person.panels.facts.talk_question_id = Some(8);
        person.panels.facts.talk_question = Some("8".into());
        person.panels.facts.talk_epoch = 4;
        let newer = Arc::new(snap);
        person.panels.press(&newer);
        person.panels.release();
        person.snap = newer;
        person.turn();
        let said: Vec<String> = heard.said().into_iter().filter(|c| c.contains("AskAnswer")).collect();
        assert_eq!(said.len(), 1, "worker {worker}: {said:?}");
        assert!(said[0].contains("question: Some(7)") && said[0].contains("epoch: 3") && said[0].contains("yes: true"), "worker {worker}: {said:?}");
        // Talk pressed there is of the same picture.
        person.turns_until("the newer question", |p| p.panels.takeover.as_ref().and_then(|t| t.displayed.as_ref()).is_some_and(|f| f.talk_question_id == Some(8)));
        person.press(Action::TalkToggle);
        let talk = heard.said().into_iter().filter(|c| c.contains("AskTalk") && c.contains("down: true")).next_back().expect("Talk");
        assert!(talk.contains("question: Some(8)") && talk.contains("epoch: 4"), "{talk}");
    }
}

/// Verify4-r21 P6 and P9 (the overlay): a question its page cannot show whole is presented nowhere on it and has no Yes there, and
/// the page says where it is answered; Talk let go names the press its picture shows.
#[test]
fn the_ask_page_answers_only_what_it_shows_whole_and_ends_only_its_press() {
    use orbiters_n4n0::status::{N4n0Confirmation, VoiceReadiness, LOCAL_APPROVAL};
    for worker in [false, true] {
        let (mut person, heard) = Person::heard();
        person.panels.stage.async_pages = worker;
        let mut snap = (*person.snap).clone();
        snap.settings.n4n0.enabled = true;
        snap.n4n0.voice.readiness = VoiceReadiness::Ready;
        snap.n4n0.account_epoch = 3;
        snap.n4n0.confirmations = vec![N4n0Confirmation { id: "n4n0-7".into(), title: String::new(), summary: "N4N0 asks to copy: ".to_string() + &"many words ".repeat(400), approve_url: format!("{LOCAL_APPROVAL}7") }];
        person.snap = Arc::new(snap.clone());
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Talk);
        for _ in 0..40 {
            person.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(person.panels.facts.talk_question.as_deref().is_some_and(|q| q.contains("chat of Orbiters")), "worker {worker}");
        assert!(person.find(Action::AskAnswer(true)).is_none() && person.find(Action::AskAnswer(false)).is_none());
        assert!(!heard.said().iter().any(|c| c.contains("Presented")), "worker {worker}: {:?}", heard.said());
        // Listening to press 41, as the page shows: let go, it names that one.
        snap.n4n0.confirmations.clear();
        snap.n4n0.listening = true;
        snap.n4n0.voice.press = Some(41);
        person.snap = Arc::new(snap.clone());
        person.turns_until("the press on the picture", |p| p.panels.takeover.as_ref().and_then(|t| t.displayed.as_ref()).or(p.panels.stage.presented.as_ref().map(|(_, f, _)| f)).is_some_and(|f| f.talk_press == Some(41)));
        person.press(Action::TalkToggle);
        let up = heard.said().into_iter().rfind(|c| c.contains("AskTalk")).expect("let go");
        assert!(up.contains("down: false") && up.contains("press: Some(41)"), "{up}");
    }
}

/// Verify3-r21 B3 (the overlay): a question is said to be presented once the Ask page's picture with it was shown, once, for the
/// member it shows; not from another page, and New conversation names the conversation that picture shows.
#[test]
fn the_ask_page_says_a_question_is_presented_when_its_picture_shows() {
    use orbiters_n4n0::status::{N4n0Confirmation, VoiceReadiness, LOCAL_APPROVAL};
    let question = |n: u64| N4n0Confirmation { id: format!("n4n0-{n}"), title: String::new(), summary: format!("N4N0 will do this if you say yes: {n}."), approve_url: format!("{LOCAL_APPROVAL}{n}") };
    for worker in [false, true] {
        let (mut person, heard) = Person::heard();
        person.panels.stage.async_pages = worker;
        let presented = || -> Vec<String> { heard.said().into_iter().filter(|c| c.contains("Presented")).collect() };
        let mut snap = (*person.snap).clone();
        snap.settings.n4n0.enabled = true;
        snap.n4n0.voice.readiness = VoiceReadiness::Ready;
        (snap.n4n0.account_epoch, snap.n4n0.conversation) = (3, 12);
        snap.n4n0.lines = vec![orbiters_n4n0::status::N4n0Line { who: orbiters_n4n0::status::N4n0Who::You, text: "Boop Sam".into(), at_ms: 1, streaming: false, refs: Vec::new() }].into();
        snap.n4n0.confirmations = vec![question(7)];
        person.snap = Arc::new(snap.clone());
        person.around = Some(Around::QuickMenu);
        person.turns(5);
        assert!(presented().is_empty(), "not from another page");
        person.press(Action::Talk);
        person.turns_until("said as presented", |_| !presented().is_empty());
        for _ in 0..10 {
            person.turn();
        }
        assert_eq!(presented().len(), 1, "worker {worker}: once: {:?}", presented());
        assert!(presented()[0].contains("question: Some(7)") && presented()[0].contains("epoch: 3") && presented()[0].contains("Overlay"), "{:?}", presented());
        snap.n4n0.confirmations = vec![question(8)];
        person.snap = Arc::new(snap.clone());
        person.turns_until("the next one", |_| presented().len() == 2);
        assert!(presented()[1].contains("question: Some(8)"));
        let act = person.find(Action::NewConversation);
        assert!(act.is_some(), "worker {worker}");
        person.press(Action::NewConversation);
        let new = heard.said().into_iter().rfind(|c| c.contains("NewConversation")).expect("New conversation");
        assert!(new.contains("conversation: Some(12)") && new.contains("epoch: 3"), "{new}");
    }
}

/// Enzo (VR feedback F4): a test the booster runs can be stopped from its page, through the hand and the host: the engine is asked to stop it.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_booster_s_test_stops_from_its_page() {
    use orbiters_booster::engine::Testing;
    use orbiters_booster::trial::{Kind, Side};
    let (mut person, heard) = Person::heard();
    let mut snap = (*person.snap).clone();
    snap.booster.overlay.report.testing = Some(Testing { kind: Kind::Programs, seconds_left: 20.0, side: Side::With, manual: true });
    person.snap = Arc::new(snap);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    // Out of All tools since 2026-12-02 (Enzo): Settings has its way in, where SteamVR is.
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Settings);
    person.turns(2);
    person.press(Action::Booster);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Booster));
    person.press(Action::Set(super::panels::Pick::Booster(super::panels::BoosterPick::StopTest)));
    let asked = heard.boosters.lock().unwrap().clone();
    assert!(asked.iter().any(|c| c.contains("StopTest")), "{asked:?}");
}

#[test]
fn review_slider_releases_round_trip_through_service_with_delayed_state() {
    use super::panels::Smoothed;
    use crate::backend::Backend;
    use crate::service::tests::{service, linked_through, until};
    let service = service();
    let (client, wire) = linked_through(&service, crate::ipc::Role::Overlay);
    let backend = Arc::new(crate::backend::Remote(client.clone()));
    let mut panels = Panels::new(backend.clone(), 2.0, true);
    let mut clock = 0.0;
    let mut turn = |panels: &mut Panels| {
        clock += 0.011;
        panels.clock = Some(clock);
        let mut snap = (*backend.view()).clone();
        // Driver status deliberately lags configured settings throughout the real UI/IPC path.
        snap.n4n0.tracking = Some(orbiters_n4n0::status::TrackingView { on: false, ms: [0; 3], note: String::new() });
        turn_of(panels, &snap, Some(Around::QuickMenu), 0);
        snap
    };
    let snap = turn(&mut panels);
    panels.open_sheet(Sheet::Tracking, "", &snap);
    panels.space_page = super::panels::SpacePage::Strengths;
    turn(&mut panels);
    let unchanged_tracker = backend.view().settings.tracking.ms[2];
    wire.hold(true);
    for (which, value) in [(Smoothed::Device(0), 90), (Smoothed::Device(1), 70), (Smoothed::QuickMenu, 60), (Smoothed::Wheel, 75)] {
        let snap = turn(&mut panels);
        let mut at = find_on(&panels, Action::Set(super::panels::Pick::SmoothingBar(which))).unwrap();
        at.1.x = (0..=1024).find(|x| super::panels::smoothing_at(*x as f32) == value).unwrap() as f32;
        panels.hover(Some(at));
        turn(&mut panels);
        panels.press(&snap);
        assert_eq!(panels.smoothing_held, Some((which, value)));
        turn(&mut panels);
        panels.release();
        panels.release();
        turn(&mut panels);
    }
    assert_eq!(backend.view().settings.tracking.ms, [90,70,unchanged_tracker]);
    assert_eq!(backend.view().settings.orbit.vr_smoothing_quick_menu_ms, 60.0);
    assert_eq!(backend.view().settings.orbit.vr_smoothing_wheel_ms, 75.0);
    wire.hold(false);
    assert!(until(|| client.snapshot().smoothing_revision == 4));
    assert_eq!(client.snapshot().settings.tracking.ms, [90,70,unchanged_tracker]);
    client.patch_smoothing(serde_json::json!({"tracking":{"ms":[65535,70,0]}}));
    assert!(until(|| client.snapshot().smoothing_revision == 5));
    assert_eq!(client.snapshot().settings.tracking.ms[0], orbiters_core::settings::TrackingSettings::MAX_MS);
    let before = client.snapshot().settings.tracking.ms;
    client.patch_smoothing(serde_json::json!({"tracking":{"ms":"invalid"}}));
    assert!(until(|| client.snapshot().smoothing_revision == 6));
    assert_eq!(client.snapshot().settings.tracking.ms, before);
}

/// A sheet a press opens comes out of what was pressed (docs/overlay-design.md, Motion): its page, its back and the pills over it on one spring, from the
/// middle of the tile towards the sheet's own; the side tiles are no part of it; it is at rest within the budget; from tab to tab nothing moves; and with
/// Reduce motion it is a cut.
#[test]
fn a_sheet_comes_out_of_the_tile_pressed_as_one_thing() {
    let opened = |reduce_motion: bool| {
        let mut person = Person::new();
        Arc::make_mut(&mut person.snap).settings.reduce_motion = reduce_motion;
        person.around = Some(Around::QuickMenu);
        // The side tiles at rest first (their own opening is other springs', one after the other).
        person.turns(3);
        for _ in 0..400 {
            if person.panels.all().all(|p| p.appear.settled()) {
                break;
            }
            person.turn();
        }
        assert!(person.panels.all().any(|p| Zone::WING.contains(&p.zone)) && person.panels.all().all(|p| p.appear.settled()), "the Quick Menu's parts came to rest");
        let tile = person.panels.all().filter(|p| Zone::WING.contains(&p.zone)).find_map(|p| p.items.iter().find(|it| it.action == Action::Worlds).map(|it| p.placed.rect.min + it.rect.center().to_vec2() * p.placed.unit));
        let tile = tile.expect("Worlds on the wing");
        person.press(Action::Worlds);
        (person, tile)
    };
    let (mut person, tile) = opened(false);
    let page = person.panels.takeover.as_ref().expect("its page").appear;
    let (morph, size) = page.morph().expect("on its way out of the tile");
    assert_eq!(morph.from, tile, "from the middle of the tile pressed");
    assert_eq!(Some(morph.to), person.panels.back_place.map(|back| back.rect.center()), "towards the sheet's middle");
    assert!((super::MORPH_FROM..1.0).contains(&size), "smaller than itself on its way: {size}");
    let own: Vec<_> = person.panels.all().filter(|p| matches!(p.zone, Zone::SheetBack | Zone::SheetCorner | Zone::SheetHint | Zone::SheetPeek)).map(|p| (p.zone, p.appear)).collect();
    assert!(own.iter().any(|(zone, _)| *zone == Zone::SheetBack), "its back is there: {own:?}");
    for (zone, appear) in &own {
        assert_eq!(*appear, page, "{zone:?} comes on the page's spring: the sheet is one thing");
    }
    // The side tiles are no part of it: they stay where they are, as they were.
    assert!(person.panels.all().filter(|p| Zone::WING.contains(&p.zone)).all(|p| p.appear.morph().is_none() && p.appear.settled()));
    // Home within the budget (22 frames at 72 Hz), every part of it, and then nothing moves.
    let turns = (22.0 / 72.0 / 0.011f32).ceil() as usize;
    person.turns(turns);
    assert!(person.panels.all().filter(|p| p.shown).all(|p| p.appear.settled() && p.appear.morph().is_none()), "at rest within the budget");
    // Another page from there is the same sheet: nothing comes out of anything.
    person.press(Action::Pictures);
    assert!(person.panels.all().all(|p| p.appear.morph().is_none() && p.appear.settled()), "tab to tab the sheet stays where it is");
    // With Reduce motion it is there at once. (One person at a time: the first goes before the next comes.)
    drop(person);
    let (person, _) = opened(true);
    assert!(person.panels.sheet_open());
    assert!(person.panels.all().all(|p| p.appear.morph().is_none() && p.appear.settled() && p.appear.alpha() == 1.0), "a cut");
}

/// Review of 2b8b3f69, on a desktop: while a sheet slides in from the tile pressed its window is up to 26 units from where it rests, and the pointer was
/// read as if it were there already, so a press beside a control's edge went to its neighbour. A part on its way is pressed where it is seen: the point of
/// the screen that shows a place of the page is that place, and the window's own corner is the page's corner.
#[test]
fn a_part_on_its_way_in_is_pressed_where_it_is_seen() {
    use super::desk_shared::{hit, off_its_place, spot};
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    for _ in 0..400 {
        if person.panels.all().all(|p| p.appear.settled()) {
            break;
        }
        person.turn();
    }
    person.press(Action::Worlds);
    let page = person.panels.takeover.as_ref().expect("its page");
    let off = off_its_place(page);
    assert!(off.length() > 1.0, "still on its way, off its place by {off:?}");
    let index = person.panels.all().count() - 1;
    let rect = page.placed.rect;
    let origin = egui::pos2(300.0, 200.0);
    let (_, corner, _) = spot(page, origin);
    for uv in [[0.5f32, 0.5], [0.02, 0.03], [0.97, 0.9]] {
        // Where that place of the page shows on the screen now, from the window's own corner.
        let seen = egui::pos2(corner[0] as f32, corner[1] as f32) + egui::vec2(uv[0], uv[1]) * rect.size() - origin.to_vec2();
        let (on, at) = hit(&person.panels, seen).expect("on the page");
        let wanted = page.to_logical(uv);
        // The window lies on whole pixels: half a pixel of it at most.
        assert!(on == index && (at - wanted).length() <= 0.75 * page.logical.x / rect.width(), "{uv:?}: read as {at:?} on part {on}, it shows {wanted:?} of part {index}");
    }
    // Inside where the page will rest, on the strip its window has not reached yet: not the page.
    let along = |off: f32, from: f32, to: f32| if off > 0.01 { from + off * 0.5 } else if off < -0.01 { to + off * 0.5 } else { (from + to) * 0.5 };
    let ahead = egui::pos2(along(off.x, rect.left(), rect.right()), along(off.y, rect.top(), rect.bottom()));
    assert!(rect.contains(ahead) && hit(&person.panels, ahead).is_none_or(|(on, _)| on != index), "where the page is not yet, it is not pressed");
    // At rest it is pressed where it rests.
    person.turns(40);
    let page = person.panels.takeover.as_ref().expect("its page");
    assert_eq!(off_its_place(page), egui::Vec2::ZERO);
    let (on, at) = hit(&person.panels, rect.center()).expect("on the page");
    assert!(on == index && (at - page.to_logical([0.5, 0.5])).length() < 1e-2, "at rest: {at:?} on part {on}");
}

/// Review of 2b8b3f69: a third tab pressed while the pill is still on its way (within its 180 ms) had it jump to the tab it was going to, and slide from
/// there. It turns from where it is, in the colour it has there.
#[test]
fn a_tab_pressed_while_the_pill_is_on_its_way_turns_it_from_where_it_is() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Worlds);
    person.turns(40);
    let width = person.panels.back_place.expect("the sheet's back").logical().x;
    let place = |person: &Person, action: Action| super::panels::head(&person.panels.facts, width).tabs.iter().find(|tab| tab.action == action).map(|tab| tab.rect).expect("its tab");
    person.press(Action::Pictures);
    person.turns(3);
    let rolling = person.panels.facts.tab_slide.expect("the pill on its way");
    assert!(rolling.at > 0.1 && rolling.at < 0.8, "well on its way, not home: {rolling:?}");
    // The next tab, by its own press, taken in the very next turn: the pill has moved one turn further by then.
    let snap = person.snap.clone();
    let mut out = super::Pressed::default();
    person.panels.act(Action::Page(Target::Instances), &snap, &mut out);
    person.turn();
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    let turned = person.panels.facts.tab_slide.expect("on its way to the third tab");
    let then = super::panels::TabSlide { at: rolling.at + 0.011 / super::TAB_SLIDE, ..rolling };
    let (was_at, was_hue) = then.now();
    assert!(turned.from.min.distance(was_at.min) < 0.01 && turned.from.max.distance(was_at.max) < 0.01, "from where it was: {:?}, it was at {was_at:?}", turned.from);
    assert_eq!(turned.hues[0], was_hue, "in the colour it had there");
    assert_eq!(turned.to, place(&person, Action::Page(Target::Instances)), "to the tab pressed");
    assert!(turned.from.center().distance(place(&person, Action::Pictures).center()) > 4.0, "not from the tab it was going to: {:?}", turned.from);
    // And it gets there, within the slide's time.
    let mut steps = 0;
    while person.panels.facts.tab_slide.is_some() && steps < 100 {
        person.turn();
        steps += 1;
    }
    assert!(steps as f32 * 0.011 <= super::TAB_SLIDE + 0.03, "home in {steps} turns");
}

/// From Instances to Pictures, turn by turn at the pace of a headset's frames until all is shown: the strips of the head handed to the back (with its
/// size), how often the back was handed beyond its head, how often the page, how often the page with a strip, and whether the pill ever slid.
fn a_tab_switchs_hand_overs(in_windows: bool) -> (Vec<([u32; 2], [u32; 4])>, usize, usize, usize, bool) {
    let mut person = Person::new();
    person.panels.tab_cut = in_windows;
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns_until_at_rest("the Instances sheet");
    person.press(Action::Pictures);
    let mut slid = person.panels.facts.tab_slide.is_some();
    // The head's rows of the back's picture, to the end of the painter's last tile over them (what changed is told in whole tiles of 32 pixels).
    let back_tall = person.panels.back_place.expect("the back").logical().y;
    let head_rows = |px: [u32; 2]| (super::panels::SHEET_HEAD / back_tall * px[1] as f32).ceil() as u32 + 32;
    // Each turn, at the pace of a headset's frames, until the pill is home and the worker's last picture is shown: what is handed over of the sheet's
    // two parts.
    let (mut strips, mut beyond, mut pages, mut page_with_a_strip) = (Vec::new(), 0usize, 0usize, 0usize);
    let began = Instant::now();
    let mut quiet = 0;
    while quiet < 12 {
        assert!(began.elapsed() < Duration::from_secs(20), "the pill never came home");
        std::thread::sleep(Duration::from_millis(if person.panels.facts.tab_slide.is_some() { 11 } else { 2 }));
        // Inspect what each simulated frame hands over. Under a parallel test run the worker can still be
        // drawing the last frame when the next tick is due, and legitimately coalesce intermediate steps.
        while person.panels.stage.painter.paint_pending() {
            assert!(began.elapsed() < Duration::from_secs(20), "the painter did not finish the tab frame");
            std::thread::sleep(Duration::from_millis(1));
        }
        let handed = turn_sized(&mut person.panels, &person.snap, person.around, person.library, 0.011, person.sheet_size);
        slid |= person.panels.facts.tab_slide.is_some();
        quiet = if handed.is_empty() && person.panels.facts.tab_slide.is_none() && !person.panels.stage.painter.busy() { quiet + 1 } else { 0 };
        let page = handed.iter().any(|(zone, ..)| *zone == Zone::Takeover);
        pages += page as usize;
        for (zone, px, area) in handed {
            match zone {
                Zone::SheetBack if area[3] > head_rows(px) => beyond += 1,
                Zone::SheetBack => {
                    strips.push((px, area));
                    page_with_a_strip += page as usize;
                }
                _ => {}
            }
        }
    }
    (strips, beyond, pages, page_with_a_strip, slid)
}

/// Review of 2b8b3f69: for each step of the pill the sheet was handed whole, its head and its page (15 megapixels a tab switch instead of 1.4 where the
/// parts are windows). A step of the pill hands over a strip of the head and nothing of the page: what a headset's parts are handed.
#[test]
fn a_step_of_the_tabs_pill_hands_over_a_strip_of_the_head() {
    let (strips, beyond, pages, page_with_a_strip, slid) = a_tab_switchs_hand_overs(false);
    assert!(slid, "the pill on its way");
    // The page is handed over for its own changes (Instances to Pictures, its list and its pictures coming in), and the back beyond its head with them.
    // A step of the pill alone is a strip of the head, and nothing of the page goes with it.
    let said = format!("{} strips, the back beyond its head {beyond} times, the page {pages} times", strips.len());
    assert!(strips.len() >= 2, "steps of the pill were handed over: {said}");
    assert_eq!(page_with_a_strip, 0, "the page went with a strip of the head: {said}");
    for (px, area) in &strips {
        assert!((area[2] - area[0]) as u64 * (area[3] - area[1]) as u64 * 4 <= px[0] as u64 * px[1] as u64, "a quarter of the sheet at most: {area:?} of {px:?}");
    }
}

/// Review of 9fd6c694: a screen's window is given to it whole for any strip that changed (Windows' layered window, a Mac's panel), so the pill's 13 steps
/// were 13 whole windows a tab switch. Where the parts are windows the pill does not slide: the head is painted once for the switch, with its page, and no
/// strip of it follows.
#[test]
fn in_windows_a_tab_switch_is_a_cut() {
    let (strips, beyond, pages, _, slid) = a_tab_switchs_hand_overs(true);
    assert!(!slid, "no slide where the parts are windows");
    assert!(beyond >= 1 && pages >= 1, "the switch itself is shown: the back {beyond} times, the page {pages} times");
    assert_eq!(strips, Vec::new(), "the head was painted again after the switch");
}

/// Review of 9fd6c694: the pill's last step is painted, and before it is read a picture of the page alone takes its place. The worker carries what the
/// unread one changed (`Change::after_untaken`), but the newest head says it is as it was, and the back was handed nothing: the pill stayed where the step
/// before last had left it until something else painted the head. What is carried is handed over whatever the newest head says, to a window and to a
/// headset's texture; and a picture of the page alone, its head as shown, still hands the back nothing.
#[test]
fn what_an_unread_picture_changed_of_the_head_is_handed_over_with_the_next() {
    use super::page_painter::{either, Change, CompleteSheet, PixelBuffer};
    let mut person = Person::new();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns_until_at_rest("the Instances sheet");
    let shown = person.panels.stage.cache.last().expect("the page shown").clone();
    let sheet = shown.composed.clone().expect("the sheet's one picture");
    let (wide, top) = (sheet.px[0], sheet.top);
    assert!(top >= 48 && wide >= 200 && sheet.px[1] >= top + 160, "{:?} with its page {top} rows down", sheet.px);
    // A headset's texture holds the picture shown.
    let mut texture = super::vr::SheetPicture::default();
    texture.adopt(sheet.clone());
    texture.changed = None;
    let other = |pixels: &mut [u8], area: [u32; 4]| for y in area[1]..area[3] { for x in area[0]..area[2] { pixels[((y * wide + x) * 4) as usize] ^= 0xff; } };
    let next = |from: &CompleteSheet, pixels: Vec<u8>, area: Option<[u32; 4]>| {
        let mut frame = shown.clone();
        frame.header.as_mut().expect("its head").changed = false;
        frame.composed = Some(CompleteSheet { pixels: PixelBuffer::of(pixels), change: Change { number: from.change.number + 1_000_000, since: from.change.number, area }, ..from.clone() });
        frame
    };
    // The pill's last step (never read) made some of the head another, and the picture made in its place changed the page: it carries both.
    let (pill, body) = ([64, 8, 160, 40], [32, top + 64, 96, top + 128]);
    let mut pixels = sheet.pixels.as_slice().to_vec();
    other(&mut pixels, pill);
    other(&mut pixels, body);
    let carried = next(&sheet, pixels.clone(), either(Some(pill), Some(body)));
    let mut handed = Vec::new();
    assert!(person.panels.publish_page(&carried, &mut |panel: &super::Panel, area: [u32; 4]| handed.push((panel.zone, area))));
    let holds = |area: [u32; 4], of: [u32; 4]| area[0] <= of[0] && area[1] <= of[1] && area[2] >= of[2] && area[3] >= of[3];
    let back = handed.iter().find(|(zone, _)| *zone == Zone::SheetBack).unwrap_or_else(|| panic!("the back is handed nothing of its head: {handed:?}"));
    assert!(holds(back.1, pill), "the back's part {:?} holds the pill's {pill:?}", back.1);
    assert!(handed.iter().any(|(zone, _)| *zone == Zone::Takeover), "and the page its own: {handed:?}");
    texture.adopt(person.panels.take_sheet_picture().expect("the picture published"));
    let part = texture.changed.take().expect("a headset's texture is handed a part");
    assert!(holds(part, pill) && holds(part, body), "a headset's part {part:?} holds the pill's {pill:?} and the page's {body:?}");
    // Then the page alone, in whole tiles of the painter that reach up into the head, which is as shown: nothing for the back.
    let published = carried.composed.as_ref().unwrap();
    let body = [32, top, 96, top + 64];
    other(&mut pixels, body);
    let page_alone = next(published, pixels, Some([0, top - top % 32 - 32, 128, top + 64]));
    let mut handed = Vec::new();
    assert!(person.panels.publish_page(&page_alone, &mut |panel: &super::Panel, area: [u32; 4]| handed.push((panel.zone, area))));
    assert_eq!(handed.iter().map(|(zone, _)| *zone).collect::<Vec<_>>(), [Zone::Takeover], "the page alone: {handed:?}");
}

/// From tab to tab the lit pill slides along the head: it starts at the old tab's place in the old tab's colour, only the head is painted for it (the page
/// once, for its own change), it is home within the budget and then nothing is painted; with Reduce motion it is a cut.
#[test]
fn the_lit_tab_slides_along_the_head_and_only_the_head_is_painted_for_it() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Worlds);
    person.turns(40);
    assert_eq!(person.panels.facts.tab_slide, None, "a sheet opening: its tab is lit where it is");
    let width = person.panels.back_place.expect("the sheet's back").logical().x;
    let place = |person: &Person, action: Action| super::panels::head(&person.panels.facts, width).tabs.iter().find(|tab| tab.action == action).map(|tab| tab.rect).expect("its tab");
    let (from, to) = (place(&person, Action::Worlds), place(&person, Action::Pictures));
    person.press(Action::Pictures);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
    let slide = person.panels.facts.tab_slide.expect("the pill on its way");
    assert_eq!((slide.from, slide.to), (from, to), "from the old tab's place to the new one's");
    assert!(slide.at < 0.2 && slide.now().0.center().distance(from.center()) < from.center().distance(to.center()) * 0.5, "still near where it left: {slide:?}");
    // Each turn of it paints the head; the page is not asked again for the pill.
    let mut pages = 0;
    let mut steps = 0;
    while person.panels.facts.tab_slide.is_some() && steps < 100 {
        let page_dirty = person.panels.takeover.as_ref().is_some_and(|p| p.dirty);
        person.turn();
        pages += page_dirty as usize;
        steps += 1;
    }
    assert!(steps as f32 * 0.011 <= super::TAB_SLIDE + 0.03, "home in {steps} turns");
    assert!(pages <= 2, "the page is painted for its own change, not for the pill: {pages} times in {steps} turns");
    person.turns(3);
    assert!(person.panels.all().filter(|p| p.shown).all(|p| !p.dirty), "and then nothing is painted");
    // With Reduce motion: a cut.
    Arc::make_mut(&mut person.snap).settings.reduce_motion = true;
    person.turns(2);
    person.press(Action::Worlds);
    person.turn();
    assert_eq!((person.panels.facts.sheet, person.panels.facts.tab_slide), (Some(Sheet::Worlds), None));
}

#[cfg(target_os = "macos")]
#[test]
fn closing_media_retires_its_mac_windows_before_the_wheel_opens() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Pictures);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
    assert!(person.panels.keeps_window(Zone::SheetBack));
    assert!(person.panels.keeps_window(Zone::Takeover));
    person.panels.close_sheet();
    person.turn();
    assert!(person.panels.keeps_window(Zone::WingWorlds));
    for menu in [Some(Around::QuickMenu), None, Some(Around::Wheel)] {
        person.around = menu;
        person.turn();
        person.panels.let_go(Instant::now());
        assert!(!person.panels.keeps_window(Zone::SheetBack));
        assert!(!person.panels.keeps_window(Zone::Takeover));
    }
    assert!(person.panels.keeps_window(Zone::WheelWorlds));
}

/// OWNER DECISION (Enzo, repeatedly; latest 2026-11-13: "I asked multiple time to make the side tiles on the quick menu stay even when a page is open"): a page opened
/// from the Quick Menu leaves its side tiles where they are, every one, to see and to point at, whichever page, and pressing one goes on from there. 2026-11-11's F8
/// had them go; that is overruled. Do not remove this test or weaken it: see AGENTS.md, "Owner decisions".
#[test]
fn the_side_tiles_stay_while_a_page_is_up() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    let wing = |person: &Person| person.panels.all().filter(|p| (Zone::WING.contains(&p.zone) || p.zone == Zone::QmCaption) && p.shown).count();
    let at_first = wing(&person);
    assert!(at_first >= 7, "the wing at first: {at_first}");
    // In a headset the wing's fifth tile is Fast walk, which opens no page (batch 1201 C); Ask N4N0's page is checked below, opened from All tools.
    let fifth = if person.panels.facts.desktop { vec![Action::Talk] } else { Vec::new() };
    for tile in [Action::Worlds, Action::Page(Target::YouTube), Action::Page(Target::Instances), Action::Pictures].into_iter().chain(fifth).chain([Action::All]) {
        person.press(tile);
        person.turns(2);
        assert!(person.panels.sheet_open(), "{tile:?} opens its sheet");
        assert_eq!(wing(&person), at_first, "{tile:?}: every tile of the wing beside it");
        assert!(person.panels.facts.beside_wing, "{tile:?}");
        // Each still answers a laser: another tile goes to its page.
        let other = if tile == Action::Pictures { Action::Worlds } else { Action::Pictures };
        let on_wing = person.panels.all().enumerate().find_map(|(i, p)| (Zone::WING.contains(&p.zone)).then(|| p.items.iter().find(|it| it.action == other).map(|it| (i, it.rect.center()))).flatten());
        let (part, at) = on_wing.unwrap_or_else(|| panic!("{tile:?}: {other:?} on the wing"));
        person.panels.hover(Some((part, at)));
        person.turn();
        person.panels.press(&person.snap.clone());
        person.turn();
        person.panels.release();
        person.turns(2);
        assert!(person.panels.sheet_open() && panels_tool_open(&person, other), "{tile:?}: the wing's {other:?} went there");
        assert_eq!(wing(&person), at_first, "{tile:?} then {other:?}: the wing still there");
        person.press(Action::CloseSheet);
        person.turns(2);
        assert!(!person.panels.sheet_open());
        assert_eq!(wing(&person), at_first, "{tile:?}: the wing as it was");
    }
    // A page reached from All tools (Settings) as well.
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Settings);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Settings));
    assert_eq!(wing(&person), at_first, "Settings: the wing beside it");
    // Ask N4N0's page, from All tools: the wing beside it as well.
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Talk);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social));
    assert_eq!(wing(&person), at_first, "Ask N4N0: the wing beside it");
}

/// Whether `action`'s tool has its page up.
fn panels_tool_open(person: &Person, action: Action) -> bool {
    super::panels::tool_is_open(&person.panels.facts, action)
}

/// The same in a headset's own layouts: the wing on either hand's side and the strip under the menu, as `vr.rs` lays them, stay with a page up (owner decision,
/// 2026-11-13; see [`the_side_tiles_stay_while_a_page_is_up`]). From the wheel the page alone shows, as before: the ring's cells are not the Quick Menu's side tiles.
#[test]
fn the_side_tiles_stay_in_every_headset_layout() {
    use super::vr;
    for (layout, places) in [("wing, right hand", vr::quick_menu_places(0)), ("wing, left hand", vr::quick_menu_places(1)), ("strip", vr::strip_places())] {
        let mut person = Person::new();
        let snap = person.snap.clone();
        let turn = |panels: &mut Panels| {
            let mut places = places.clone();
            panels.way_back(Some(Around::QuickMenu), &mut places);
            panels.takeover_place = Some(vr::sheet_place(Zone::Takeover));
            panels.back_place = Some(vr::sheet_place(Zone::SheetBack));
            panels.set_open(Some(Around::QuickMenu), places, &snap);
            panels.follow(&snap, 0);
            panels.menu_turn(&snap);
            panels.step_springs(0.011);
            panels.paint(&snap, |_, _| {});
        };
        for _ in 0..3 { turn(&mut person.panels); }
        let tiles = |panels: &Panels| panels.all().filter(|p| Zone::WING.contains(&p.zone) || matches!(p.zone, Zone::QmStrip | Zone::QmCaption)).map(|p| p.zone).collect::<Vec<_>>();
        let before = tiles(&person.panels);
        assert!(!before.is_empty(), "{layout}");
        person.panels.open_sheet(Sheet::Pictures, "Media", &snap);
        for _ in 0..3 { turn(&mut person.panels); }
        assert!(person.panels.sheet_open(), "{layout}");
        assert_eq!(tiles(&person.panels), before, "{layout}: the side tiles stay with a page up");
        // Laid where vr.rs lays them with a page up, none lies over the page.
        let page = [Zone::SheetBack, Zone::Takeover].map(|z| vr::clear_of_sheet(vr::sheet_place(z), true).rect);
        for part in person.panels.all().filter(|p| before.contains(&p.zone)) {
            let at = vr::clear_of_sheet(part.placed, true).rect;
            assert!(page.iter().all(|r| !r.intersects(at)), "{layout}: {:?} at {at:?} over the page {page:?}", part.zone);
        }
    }
}

/// Enzo, 2026-11-11 (F22): the tile or tab of the tool whose page is open, pressed again, closes the page and VRChat's menu is there under it. Pressed on another tool it
/// goes there; pressed within the page it does what it does there.
#[test]
fn the_open_tool_pressed_again_closes_its_page() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    // From the wing, then its own tab in the head.
    person.press(Action::Pictures);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
    let head = person.panels.all().position(|p| p.zone == Zone::SheetBack).expect("the head");
    let tab = person.panels.all().nth(head).and_then(|p| p.items.iter().find(|i| i.action == Action::Pictures)).map(|i| i.rect.center()).expect("its tab in the head");
    // Its tab in the head, as the wing's tile beside it would.
    person.panels.hover(Some((head, tab)));
    person.turn();
    let pressed = person.panels.press(&person.snap.clone());
    person.turn();
    person.panels.release();
    person.turn();
    person.turns(2);
    assert!(pressed.clicked, "it clicks");
    assert_eq!(person.panels.facts.sheet, None, "Pictures pressed again: closed");
    assert!(person.panels.all().any(|p| p.zone == Zone::WingPictures), "the menu as it was");
    // Another tool's tab goes there, and that one again closes it.
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    person.press(Action::Worlds);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Worlds), "another tab: another page");
    person.press(Action::Worlds);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None, "Worlds pressed again: closed");
    // YouTube is the menu's page of that name, or its results.
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None, "YouTube pressed again: closed");
    // All tools has no tabs: what is on its page opens what it says.
    person.press(Action::All);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All));
    assert!(!person.panels.all().filter(|p| p.zone == Zone::SheetBack).any(|p| p.items.iter().any(|i| i.action == Action::All)), "All tools' head has no tabs");
    person.press(Action::Pictures);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures), "a card of All tools opens its tool");
    // And the next opening of the menu is a menu with nothing open.
    person.press(Action::Pictures);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None);
    person.around = None;
    person.turns(2);
    person.around = Some(Around::QuickMenu);
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, None);
}

/// Batch 1212 items 2 & 3: the Hide button hides Orbiters into persistent hidden mode, leaving ONLY the "Show Orbiters" pill
/// positioned above the top-right of VRChat's Quick Menu group (clear of the Quick Menu, its header, and both wings).
/// Pressing "Show Orbiters" brings the menus back.
#[test]
fn the_way_to_vrchat_s_menus_keeps_its_place_on_the_head() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Pictures);
    person.turns(2);
    let button = person.panels.all().find(|p| p.zone == Zone::SheetBack).and_then(|p| p.items.iter().find(|i| i.action == Action::Peek)).map(|i| i.rect).expect("on the head");
    assert!(button.top() >= 0.0 && button.bottom() <= super::panels::SHEET_HEAD, "in the head: {button:?}");
    let pill = person.panels.all().find(|p| p.zone == Zone::SheetPeek).map(|p| (p.placed, p.shown)).expect("the pill");
    assert!(!pill.1, "the pill shows only while hidden");
    for vrc in [zones::VRCHAT_QM_MAIN, zones::VRCHAT_QM_HEADER, zones::VRCHAT_QM_LEFT_WING, zones::VRCHAT_QM_RIGHT_WING, zones::VRCHAT_QM_BOTTOM] {
        assert!(!pill.0.rect.intersects(vrc), "pill {:?} must not overlap VRChat {vrc:?}", pill.0.rect);
    }
    person.press(Action::Peek);
    person.turns(2);
    let shown: Vec<Zone> = person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect();
    assert_eq!(shown, vec![Zone::SheetPeek], "only the Show Orbiters pill");
    person.press(Action::Peek);
    person.turns(2);
    assert!(person.panels.all().all(|p| p.shown != (p.zone == Zone::SheetPeek)), "all back, the pill away");
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures));
}

/// Batch 1212 item 2: Hide persists across VRChat Quick Menu close/reopen and across app/settings reload
/// (drawing only the "Show Orbiters" pill), until "Show Orbiters" is pressed; an explicit request to open
/// an Orbiters page unhides and counts as Show.
#[test]
fn hide_persists_across_menu_openings_and_reloads_and_explicit_page_shows() {
    {
        let mut person = Person::new();
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Pictures);
        person.turns(2);
        // Click Hide ("Hide Orbiters" eye button in the head).
        person.press(Action::Peek);
        person.turns(2);
        assert!(person.panels.hidden(), "hidden after pressing Hide");
        let shown: Vec<Zone> = person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect();
        assert_eq!(shown, vec![Zone::SheetPeek], "only Show Orbiters pill while hidden");
        // Close VRChat's Quick Menu, then reopen it: stays hidden, drawing only the Show Orbiters pill.
        person.around = None;
        person.turns(2);
        person.around = Some(Around::QuickMenu);
        person.turns(2);
        assert!(person.panels.hidden(), "hidden survives Quick Menu close and reopen");
        let shown: Vec<Zone> = person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect();
        assert_eq!(shown, vec![Zone::SheetPeek], "still only Show Orbiters pill on next opening");
        // Pressing Show Orbiters from hidden state unhides and restores the Quick Menu tiles.
        person.press(Action::Peek);
        person.turns(2);
        assert!(!person.panels.hidden(), "Show Orbiters clears hidden");
        assert!(person.panels.all().any(|p| p.zone == Zone::WingWorlds && p.shown), "side tiles return");
    }
    // Simulate app restart / settings reload with `orbit.hidden = true` saved on disk.
    let saved = serde_json::to_string(&orbiters_core::settings::OrbitSettings { hidden: true, ..Default::default() }).unwrap();
    let loaded: orbiters_core::settings::OrbitSettings = serde_json::from_str(&saved).unwrap();
    assert!(loaded.hidden, "OrbitSettings round-trips hidden=true");
    let mut restarted = Person::new();
    let mut snap = (*restarted.snap).clone();
    snap.settings.orbit = loaded;
    restarted.snap = Arc::new(snap);
    restarted.around = Some(Around::QuickMenu);
    restarted.turns(3);
    assert!(restarted.panels.hidden(), "restarted overlay honors persisted hidden=true");
    let shown: Vec<Zone> = restarted.panels.all().filter(|p| p.shown).map(|p| p.zone).collect();
    assert_eq!(shown, vec![Zone::SheetPeek], "only Show Orbiters pill after restart");
    // Explicit request to open an Orbiters page unhides and counts as Show.
    restarted.panels.open_all_tools(&restarted.snap.clone());
    restarted.turns(2);
    assert!(!restarted.panels.hidden(), "explicit page request counts as Show");
    assert_eq!(restarted.panels.facts.sheet, Some(Sheet::All));
    assert!(restarted.panels.all().any(|p| p.zone == Zone::Takeover && p.shown), "requested sheet is visible");
}

/// Batch 1212 item 1: Free space chip floats above every page in Zone::SheetCorner (both VR laser and desktop mouse),
/// opens Sheet::FreeSpace with no head tab lit, hides in hidden mode, and never repaints on idle turns.
#[test]
fn free_space_chip_opens_sheet_in_vr_and_desktop_without_idle_repaints() {
    if !crate::controller::vrchat_cache::HERE {
        return;
    }
    use crate::parts::quick_clean::{Row, State as CleanState, Status as CleanStatus};
    for desktop in [false, true] {
        let mut person = Person::new();
        let mut snap = (*person.snap).clone();
        snap.steamvr.running = !desktop;
        snap.n4n0.desktop_mode = desktop;
        snap.quick_clean = CleanStatus {
            state: CleanState::Measured,
            cache_plan: 1,
            rows: vec![Row { id: "cache".into(), title: "Worlds & avatars".into(), cost: "".into(), bytes: 2_362_232_013, default_on: true, vrchat: false, outcome: None }],
            captures: Vec::new(),
            vrchat_running: false,
            said: None,
            cleaned: false,
            ..Default::default()
        };
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);

        // Open a tabbed page (Pictures) — works in both VR and desktop in every language.
        person.press(Action::Pictures);
        person.turns(3);
        // Head row has NO Free space button (it lives in Zone::SheetCorner above the page).
        let head = person.panels.all().find(|p| p.zone == Zone::SheetBack).expect("head");
        assert!(!head.items.iter().any(|i| i.action == Action::FreeSpace), "desktop={desktop}: Free space is not in head row");

        // Zone::SheetCorner has the Free space chip immediately left of the status chip, with the cached amount.
        let (corner_idx, fs_center) = person
            .panels
            .all()
            .enumerate()
            .find_map(|(i, p)| {
                (p.zone == Zone::SheetCorner)
                    .then(|| p.items.iter().find(|it| it.action == Action::FreeSpace).map(|it| (i, it.rect.center())))
                    .flatten()
            })
            .unwrap_or_else(|| panic!("desktop={desktop}: Free space chip missing in Zone::SheetCorner"));
        assert_eq!(person.panels.facts.free_space_bytes, 2_362_232_013);

        // Laser/mouse hover hits the chip cleanly.
        person.panels.hover(Some((corner_idx, fs_center)));
        person.turn();
        let corner_panel = person.panels.all().nth(corner_idx).expect("corner");
        assert_eq!(
            corner_panel.hover.and_then(|h| corner_panel.items.get(h)).map(|it| it.action),
            Some(Action::FreeSpace),
            "desktop={desktop}: hover hits Free space chip"
        );

        // Click opens Sheet::FreeSpace, lights NO tab in the head row.
        person.panels.press(&person.snap.clone());
        person.turn();
        person.panels.release();
        person.panels.hover(None);
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::FreeSpace), "desktop={desktop}: opens Free space sheet");
        let head_items = person.panels.all().find(|p| p.zone == Zone::SheetBack).unwrap().items.clone();
        assert!(
            head_items.iter().all(|it| !matches!(it.look, super::panels::Look::HeadTab { on: true, .. })),
            "desktop={desktop}: no head tab lit while Free space sheet is open"
        );

        // Idle turns do NOT repaint Zone::SheetCorner while nothing on it changes.
        let mut corner_paints = 0usize;
        for _ in 0..10 {
            person.panels.follow(&person.snap, 0);
            person.panels.step_springs(0.05);
            person.panels.paint(&person.snap, |panel, _| {
                if panel.zone == Zone::SheetCorner {
                    corner_paints += 1;
                }
            });
        }
        assert_eq!(corner_paints, 0, "desktop={desktop}: Zone::SheetCorner never repaints at rest");

        // After a clean finishes, the chip refreshes its amount and repaints once.
        let mut cleaned_snap = (*person.snap).clone();
        cleaned_snap.quick_clean.rows[0].bytes = 0;
        cleaned_snap.quick_clean.cleaned = true;
        person.snap = Arc::new(cleaned_snap);
        person.turn();
        assert_eq!(person.panels.facts.free_space_bytes, 0, "desktop={desktop}: amount refreshed after clean");

        // Hidden mode hides Zone::SheetCorner (only Show Orbiters pill stays).
        person.press(Action::Peek);
        person.turns(2);
        let shown: Vec<Zone> = person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect();
        assert_eq!(shown, vec![Zone::SheetPeek], "desktop={desktop}: hidden mode hides Free space chip");

        // Unhide and Back returns to Pictures.
        person.press(Action::Peek);
        person.turns(2);
        person.press(Action::Back);
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures), "desktop={desktop}: Back returns to Pictures");
    }
}

/// Batch 1214 item 20 (the owner, img 05: "0 KB" in a world while VRChat downloaded avatars): the overlay's Free space amount follows
/// the live re-measure, which changes the rows' sizes alone (no new state, clean or plan), and counts VRChat's downloads while VRChat
/// runs (a press frees them once it is closed). Before, the amount was counted again only when a measure or a clean ended, and left
/// VRChat's rows out while it ran: in a world it could only say what Orbiters' own caches held.
#[test]
fn the_overlay_s_free_space_amount_follows_what_vrchat_downloads() {
    if !crate::controller::vrchat_cache::HERE {
        return;
    }
    use crate::parts::quick_clean::{Row, State as CleanState, Status as CleanStatus};
    for desktop in [false, true] {
        let mut person = Person::new();
        let mut snap = (*person.snap).clone();
        snap.steamvr.running = !desktop;
        snap.n4n0.desktop_mode = desktop;
        snap.quick_clean = CleanStatus {
            state: CleanState::Measured,
            cache_plan: 7,
            rows: vec![
                Row { id: "vrchat-downloads".into(), title: "Worlds & avatars".into(), cost: "".into(), bytes: 0, default_on: true, vrchat: true, outcome: None },
                Row { id: "recordings".into(), title: "Recordings".into(), cost: "".into(), bytes: 0, default_on: true, vrchat: false, outcome: None },
            ],
            vrchat_running: true,
            ..Default::default()
        };
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Pictures);
        person.turns(3);
        assert_eq!(person.panels.facts.free_space_bytes, 0, "desktop={desktop}: right after a clean");
        // People arrive: the live re-measure finds VRChat's downloads grown, nothing else changes.
        for grown in [180_000_000u64, 420_000_000] {
            let mut later = (*person.snap).clone();
            later.quick_clean.rows[0].bytes = grown;
            person.snap = Arc::new(later);
            person.turn();
            assert_eq!(person.panels.facts.free_space_bytes, grown, "desktop={desktop}: the amount follows the downloads while VRChat runs");
        }
        // The sheet itself shows the size on VRChat's row, and says it waits for VRChat to close.
        person.press(Action::FreeSpace);
        person.turns(2);
        let fs = &person.panels.facts.free_space;
        assert_eq!(fs.status.row("vrchat-downloads").map(|r| r.bytes), Some(420_000_000), "desktop={desktop}");
        assert_eq!(fs.status.estimate(&fs.choice, fs.now_day_secs), 420_000_000);
        assert_eq!(fs.status.total(&fs.choice, fs.now_day_secs), 0, "a press now leaves VRChat's rows");
    }
}

/// Enzo's IMG6 (F25): one silhouette whatever the page, in either look. The page as submitted lies inside its sheet's shape: nothing of it outside the back's corners,
/// as the headset is given them in one picture ([`super::vr::compose_sheet`]).
#[test]
fn every_page_has_its_sheet_s_corners() {
    use orbiters_core::settings::MenuLook;
    for (look, worker) in [(MenuLook::Modern, false), (MenuLook::Retro, false), (MenuLook::Modern, true), (MenuLook::Retro, true)] {
        for opens in [Action::All, Action::Worlds, Action::Pictures, Action::Page(Target::YouTube), Action::Page(Target::Instances)] {
            let mut person = Person::new();
            person.panels.stage.async_pages = worker;
            let mut snap = (*person.snap).clone();
            snap.settings.orbit.theme = look;
            person.snap = Arc::new(snap);
            person.around = Some(Around::QuickMenu);
            person.turns(3);
            person.press(opens);
            person.turns_until("its parts painted", |p| p.panels.all().all(|part| part.painted || !part.shown));
            person.turns(3);
            let back = person.panels.all().find(|p| p.zone == Zone::SheetBack).expect("a back");
            let page = person.panels.takeover.as_ref().expect("a page");
            let top = super::vr::page_row(back, page).expect("one picture");
            // The worker's page and head apart, as they went into the sheet's one picture.
            let apart = person.panels.stage.cache.last().and_then(|f| f.apart.clone()).filter(|_| worker);
            let (page_pixels, back_pixels) = apart.unwrap_or_else(|| (page.pixels().to_vec(), back.pixels().to_vec()));
            let whole = super::vr::compose_sheet(&back_pixels, back.px, &page_pixels, page.px, top);
            if worker {
                assert!(person.panels.stage.cache.last().unwrap().composed.as_ref().unwrap().pixels.as_slice() == whole, "{look:?} {opens:?}: the sheet's picture is its head's and its page's");
            }
            let [w, h] = back.px;
            let alpha = |pixels: &[u8], x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
            // At the foot's corners, where the page reaches: nothing of it where its back is not. (Off a pixel and a half of the straight sides, whose outer pixel the
            // back's edge feathers; along the corners' arcs two edges smoothed two ways differ by a part of a pixel.)
            let corner = 40;
            let mut worst = (0i32, 0, 0);
            for y in top..top + page.px[1] {
                for x in (2..corner).chain(w - corner..w - 2) {
                    let past = alpha(&whole, x, y) as i32 - alpha(&back_pixels, x, y) as i32;
                    if past > worst.0 {
                        worst = (past, x, y);
                    }
                }
            }
            assert!(worst.0 <= 64, "{look:?} {opens:?}: the page reaches {} past its sheet's corners at ({}, {})", worst.0, worst.1, worst.2);
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(alpha(&whole, x, y), 0, "{look:?} {opens:?}: its corner ({x}, {y}) is round");
            }
            assert!(alpha(&whole, w / 2, h / 2) > 250, "{look:?} {opens:?}: solid in its middle");
        }
    }
}


/// Review of nightly.64, R3: Best look's opening gives the sheets a new background every frame. Each frame cancelled the page the worker was painting
/// and the one it had finished but not handed over: with a frame between every page finished and the turn that takes it (a worker slower than a
/// frame), a page opened during an opening never came. Here an opening's frame comes between each page the worker finishes and its hand-over: the
/// page is shown all the same, at once.
#[test]
fn a_page_opened_while_the_background_opens_is_shown_during_the_opening() {
    let mut person = Person::new();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(4);
    person.panels.open_sheet(Sheet::Settings, "Settings", &person.snap);
    let mut shown_at = None;
    for turn in 0..12 {
        let (ready, finished) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel();
        person.panels.stage.painter.gate_publish(Some((ready, wait)));
        person.turn();
        if person.panels.takeover.as_ref().is_some_and(|p| p.painted) {
            shown_at = Some(turn);
            person.panels.stage.painter.gate_publish(None);
            break;
        }
        // Whatever the worker paints this turn: a page, once painted and before it is handed over, gets the opening's next frame first.
        let start = Instant::now();
        loop {
            if finished.try_recv().is_ok() {
                person.panels.paint_sheets_again();
                go.send(()).unwrap();
            }
            if !person.panels.stage.painter.painting() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "the worker never finished its page");
            std::thread::sleep(Duration::from_millis(1));
        }
        person.panels.stage.painter.gate_publish(None);
    }
    assert!(shown_at.is_some_and(|turn| turn <= 3), "the page came at turn {shown_at:?} of an opening's frames (none: never during the opening)");
}

#[test]
fn worker_switches_publish_matching_page_header_and_hit_geometry() {
    let mut person = Person::new();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(4);
    person.panels.open_sheet(Sheet::Settings, "Settings", &person.snap);
    person.turns_until("settings worker frame", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
    let settings = person.panels.takeover.as_ref().unwrap().pixels().to_vec();
    let epoch = person.panels.stage.epoch;
    person.panels.open_sheet(Sheet::Tracking, "Tracking", &person.snap);
    person.turn();
    if !person.panels.takeover.as_ref().unwrap().painted {
        assert!(person.panels.takeover.as_ref().unwrap().items.is_empty(), "a cold blank page has no targets");
    }
    person.turns_until("tracking worker frame", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
    person.panels.open_sheet(Sheet::Settings, "Settings", &person.snap);
    person.turn();
    assert!(person.panels.stage.epoch > epoch);
    let page = person.panels.takeover.as_ref().unwrap();
    assert_eq!(page.pixels(), settings, "A-B-A restores A on the next turn");
    let (_, shown, _) = person.panels.stage.presented.as_ref().unwrap();
    assert_eq!(shown.sheet, Some(Sheet::Settings));
    assert_eq!(page.items, super::panels::sheet_items(Sheet::Settings, shown));
    let back = person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap();
    assert_eq!(back.items, super::panels::items(back.zone, back.logical, shown));
    assert!(super::vr::page_row(back, page).is_some());
    // Invalidation also invalidates the page-cache identity, so old language/look results cannot return.
    let before = person.panels.stage.epoch;
    person.panels.paint_all_again();
    assert!(person.panels.stage.epoch > before);
    assert!(person.panels.stage.cache.is_empty());
}


#[test]
fn special_pages_consume_the_outer_paint_request() {
    for sheet in [Sheet::Menu, Sheet::Worlds] {
        let mut person = Person::new();
        person.around = Some(Around::QuickMenu);
        person.turns(4);
        if sheet == Sheet::Worlds {
            person.panels.act(Action::Worlds, &person.snap, &mut super::Pressed::default());
        } else {
            person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::States;
            person.panels.open_sheet(sheet, "", &person.snap);
        }
        let panel = person.panels.takeover.as_mut().unwrap();
        panel.dirty = true;
        panel.painted = false;
        person.panels.paint(&person.snap, |_, _| {});
        assert!(!person.panels.takeover.as_ref().unwrap().dirty, "{sheet:?} left a consumed paint request pending");
    }
}


#[test]
fn review_every_page_paints_off_the_overlay_thread() {
    for sheet in [Sheet::Menu, Sheet::Worlds] {
        let mut person = Person::new();
        person.panels.stage.async_pages = true;
        person.around = Some(Around::QuickMenu);
        person.turns(4);
        if sheet == Sheet::Worlds { person.panels.act(Action::Worlds, &person.snap, &mut super::Pressed::default()); }
        else { person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::States; person.panels.open_sheet(sheet, "", &person.snap); }
        let before = person.panels.stage.canvas.direct_paints;
        person.panels.takeover.as_mut().unwrap().painted = false;
        person.panels.paint(&person.snap, |_, _| {});
        assert_eq!(person.panels.stage.canvas.direct_paints, before, "{sheet:?} painted on the overlay thread");
        person.turns_until("the worker paints its page", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted));
    }
}

#[test]
fn review_menu_navigation_acts_on_the_visible_row_after_unrelated_arrivals() {
    for change in [0, 1, 2] {
        let mut person = Person::new();
        person.panels.stage.async_pages = true;
        person.around = Some(Around::QuickMenu);
        person.turns(4);
        person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Photo;
        person.panels.stage.host.menu.open = true;
        person.panels.open_sheet(Sheet::Menu, "", &person.snap);
        person.turns_until("the displayed menu", |p| p.panels.stage.presented_scene.as_ref().and_then(|s| s.menu()).is_some()
            && p.panels.takeover.as_ref().is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
        let shown = person.panels.stage.presented_scene.as_ref().unwrap().menu().unwrap();
        let page = orbiters_n4n0_core::menu::layout::shown(shown);
        let element = page.elements.iter().position(|e| e.target == Target::History).expect("the displayed History row");
        assert!(orbiters_n4n0_core::menu::layout::state(shown, &page.elements[element]).pointable());
        // Freeze the published picture, then let unrelated backend data arrive before the press.
        person.panels.stage.host.menu.heard = Some("arrived after painting".into());
        if change == 1 { person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results; }
        if change == 2 { person.panels.stage.host.menu.pages = orbiters_n4n0_core::menu::Pages::Four; }
        person.panels.takeover.as_mut().unwrap().hover = Some(element);
        person.panels.press(&person.snap);
        assert_eq!(person.panels.stage.host.menu.page,
            match change { 0 => orbiters_n4n0_core::menu::Page::History, 1 => orbiters_n4n0_core::menu::Page::Results, _ => orbiters_n4n0_core::menu::Page::Photo },
            "the same displayed navigation survives unrelated arrivals; a different page rejects it");
    }
}

#[test]
fn review_menu_navigation_keeps_context_and_indexed_actions_guarded() {
    use orbiters_n4n0_core::menu::{Menu, Page, Pages, Typing};
    use orbiters_n4n0_core::menu::layout;
    let accepts = |shown: &Menu, live: &Menu, target| {
        let page = layout::shown(shown);
        let index = page.elements.iter().position(|e| e.target == target).expect("the shown control");
        super::menu_press_compatible(shown, live, index)
    };
    let mut shown = Menu::default();
    shown.open = true;
    shown.pages = Pages::ALL;
    shown.page = Page::Type;
    shown.typing = Typing::StateName;
    let mut live = shown.clone();
    live.heard = Some("an unrelated arrival".into());
    assert!(accepts(&shown, &live, Target::Back));
    live.typing = Typing::Suggestion;
    assert!(!accepts(&shown, &live, Target::Back), "Back must keep its destination");
    shown.page = Page::Results;
    let mut live = shown.clone();
    live.heard = Some("an unrelated arrival".into());
    assert!(!accepts(&shown, &live, Target::Copy(0)), "indexed actions keep strict state validation");
}

#[test]
fn review_a_stale_invite_press_never_invites_a_new_row() {
    for cached in [false, true] {
        let (mut person, heard) = Person::heard();
        person.panels.stage.async_pages = true;
        person.around = Some(Around::QuickMenu);
        person.turns(4);
        person.panels.open_sheet(Sheet::Instances, "Instances", &person.snap);
        person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Instances;
        person.turn();
        person.panels.takeover.as_mut().unwrap().dirty = true;
        let a = super::panels::WorldVisit { world_id: "wrld_a".into(), name: "Shown A".into(), location: "wrld_a:111".into(), ..Default::default() };
        person.panels.facts.worlds_visited = vec![a];
        let began = Instant::now();
        while !person.panels.takeover.as_ref().unwrap().painted || person.panels.stage.painter.busy() {
            assert!(began.elapsed() < Duration::from_secs(10));
            person.panels.paint(&person.snap, |_, _| {});
            std::thread::sleep(Duration::from_millis(2));
        }
        person.panels.facts.worlds_visited = vec![super::panels::WorldVisit { world_id: "wrld_b".into(), name: "New B".into(), location: "wrld_b:222".into(), ..Default::default() }];
        if cached {
            person.panels.open_sheet(Sheet::Settings, "", &person.snap);
            person.panels.open_sheet(Sheet::Instances, "Instances", &person.snap);
            person.panels.paint(&person.snap, |_, _| {});
        }
        let i = person.panels.list.len();
        let at = person.panels.takeover.as_ref().unwrap().items.iter().find(|x| x.action == Action::Invite(0, 0)).unwrap_or_else(|| panic!("cached={cached}, items={:?}, cache={:?}", person.panels.takeover.as_ref().unwrap().items, person.panels.stage.cache.iter().map(|f| (f.key(), f.items.len())).collect::<Vec<_>>())).rect.center();
        person.panels.hover(Some((i, at)));
        person.panels.press(&person.snap);
        person.panels.release();
        if let Some(action) = person.panels.pressed_late.take() { person.panels.act(action, &person.snap, &mut super::Pressed::default()); }
        assert_eq!(person.panels.invited.as_ref().map(|x| x.0.as_str()), Some("wrld_a:111"), "cached {cached}: the shown row must retain its source");
        assert!(heard.said().iter().any(|s| s.contains("wrld_a:111")), "the backend must receive A");
    }
}

#[test]
fn review_shell_pictures_are_rendered_off_the_overlay_thread() {
    let mut person = Person::with_a_song(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu);
    person.turns_until("shell pictures", |p| !p.panels.is_empty() && p.panels.all().all(|p| p.painted));
    assert!(person.panels.all().all(|p| p.canvas.direct_paints == 0));
}
#[test]
fn review_streamed_ask_words_and_answers_reach_the_published_picture() {
    use orbiters_n4n0::status::{N4n0Line, N4n0Who, ProvisionalSpeech, VoiceReadiness};
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(4);
    person.panels.open_sheet(Sheet::Social, super::panels::social_sheet::TITLE, &person.snap);
    for words in ["what", "what is", "what is new"] {
        let s = Arc::make_mut(&mut person.snap); s.settings.n4n0.enabled = true; s.n4n0.voice.readiness = VoiceReadiness::Ready; s.n4n0.voice.speech = true; s.n4n0.voice.automatic = true; s.n4n0.voice.provisional = Some(ProvisionalSpeech { listen: 3, text: words.into() });
        person.turn();
        person.turns_until("live words on the picture", |p| p.panels.stage.presented.as_ref().is_some_and(|(_,f,_)| f.talk_heard.as_deref() == Some(words)));
    }
    for words in ["Here", "Here is", "Here is the answer."] {
        Arc::make_mut(&mut person.snap).n4n0.lines = vec![N4n0Line { who: N4n0Who::N4n0, text: words.into(), at_ms: 0, streaming: true, refs: Vec::new() }].into();
        person.turn();
        person.turns_until("streamed answer on the picture", |p| p.panels.stage.presented.as_ref().is_some_and(|(_,f,_)| f.talk_lines.last().is_some_and(|(_,s)| s == words)));
    }
}

#[test]
fn review_camera_web_frames_and_header_stop_repaint_on_the_worker() {
    use super::panels::WebState;
    let mut person = Person::new(); person.panels.stage.async_pages = true;
    person.around = Some(Around::Camera);
    Arc::make_mut(&mut person.snap).camera_open_said = Some(true);
    person.panels.web = Some(super::camera_web::CameraWeb::open("https://orbiters.cc"));
    for color in [egui::Color32::RED, egui::Color32::BLUE] {
        let web = person.panels.web.as_mut().unwrap(); web.frame = Some(egui::ColorImage::filled([32,32], color).into()); web.state = WebState::Shown; web.fresh = true;
        for panel in &mut person.panels.list { panel.dirty = true; }
        person.turn();
        person.turns_until("camera web frame", |p| p.panels.list.iter().find(|p| p.zone == Zone::CameraWeb).is_some_and(|p| p.painted && !p.dirty) && !p.panels.stage.painter.busy());
        let panel = person.panels.list.iter().find(|p| p.zone == Zone::CameraWeb).unwrap();
        assert_eq!(panel.canvas.direct_paints, 0);
        assert!(panel.displayed.as_ref().unwrap().camera.web.as_ref().unwrap().picture.is_some());
        assert!(panel.pixels().chunks_exact(4).any(|p| p == color.to_array()), "camera web texture did not reach the shown picture");
    }
    person.around = Some(Around::QuickMenu); person.turns(2);
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    Arc::make_mut(&mut person.snap).capture.state = crate::state::CaptureState::Recording;
    person.turns_until("header Stop", |p| p.find(Action::StopRecording).is_some());
    let head = person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap();
    assert_eq!(head.canvas.direct_paints, 0); assert!(head.displayed.as_ref().unwrap().recording);
    person.press(Action::StopRecording);
    person.turns_until("Stopping header", |p| p.panels.list.iter().find(|p| p.zone == Zone::SheetBack).is_some_and(|p| p.displayed.as_ref().is_some_and(|f| f.rec_stopping)));
    assert!(person.find(Action::StopRecording).is_none());
}

#[test]
fn review_a_held_or_cached_video_press_keeps_the_shown_source() {
    use orbiters_n4n0_core::youtube::Video;
    let video = |id: &str| Video { id: id.into(), title: id.into(), channel: String::new(), duration: None, live: false };
    for cached in [false, true] { for reorder in [false, true] {
        let (mut person, heard) = Person::heard();
        {
            let snap = Arc::make_mut(&mut person.snap);
            snap.n4n0.avatar_read = true;
            snap.n4n0.prop_sync = Some(1);
            snap.n4n0.can_drop = true;
        }
        person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(4);
        person.panels.open_sheet(Sheet::Results, "", &person.snap);
        person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results; person.turn();
        person.panels.stage.host.menu.open = true;
        person.panels.stage.host.menu.can_drop = true; person.panels.stage.host.menu.copied = Some("aaaaaaaaaaa".into());
        person.panels.stage.host.menu.results = vec![video("aaaaaaaaaaa")];
        person.panels.facts.videos = vec![super::panels::VideoTile { id: "aaaaaaaaaaa".into(), title: "Shown A".into(), channel: String::new(), duration: None, picture: None }];
        person.panels.facts.video_copied = Some(0); person.panels.takeover.as_mut().unwrap().dirty = true;
        let start = Instant::now();
        loop { person.panels.paint(&person.snap, |_,_| {}); if person.panels.stage.presented.as_ref().is_some_and(|(_,f,_)| f.videos.first().is_some_and(|v| v.id == "aaaaaaaaaaa")) && !person.panels.stage.painter.busy() { break; } assert!(start.elapsed() < Duration::from_secs(10)); std::thread::sleep(Duration::from_millis(2)); }
        if cached { person.panels.open_sheet(Sheet::Settings, "", &person.snap); person.panels.open_sheet(Sheet::Results, "", &person.snap); person.panels.paint(&person.snap, |_,_| {}); }
        let i = person.panels.list.len();
        let at = person.panels.takeover.as_ref().unwrap().items.iter().find(|i| i.action == Action::VideoDrop(0)).unwrap_or_else(|| panic!("cached={cached}, items={:?}, cache={:?}", person.panels.takeover.as_ref().unwrap().items, person.panels.stage.cache.iter().map(|f| (f.key(), f.items.len())).collect::<Vec<_>>())).rect.center();
        person.panels.hover(Some((i, at))); person.panels.press(&person.snap);
        assert!(person.panels.drag.is_some(), "the press waits for release");
        person.panels.stage.host.menu.results = if reorder { vec![video("bbbbbbbbbbb"), video("aaaaaaaaaaa")] } else { vec![video("bbbbbbbbbbb")] };
        if !reorder { person.panels.stage.host.menu.copied = Some("bbbbbbbbbbb".into()); }
        person.panels.release();
        let action = person.panels.pressed_late.take().unwrap(); person.panels.act(action, &person.snap, &mut super::Pressed::default());
        let said = heard.said();
        assert!(!said.iter().any(|s| s.contains("bbbbbbbbbbb")), "cached={cached}, reorder={reorder}: shown A dispatched B: {said:?}");
        assert_eq!(said.iter().filter(|s| s.contains("aaaaaaaaaaa")).count(), usize::from(reorder), "a surviving shown source must still work");
    } }
}

#[test]
fn review_the_instance_chooser_paints_and_returns_on_the_page_worker() {
    use crate::overlay::worlds::panel::{Page, Status, Target as WTarget};
    let (mut person, heard) = Person::heard(); person.panels.stage.async_pages = true;
    let snap = Arc::make_mut(&mut person.snap); snap.vrchat_login.allowed = true;
    snap.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_replay".into(), display_name: "Replay".into(), ..Default::default() });
    person.around = Some(Around::QuickMenu); person.turns(3); person.press(Action::Worlds);
    let found = orbiters_core::maps::FoundWorld { world: orbiters_core::maps::World { world_id: "wrld_replay".into(), name: "Replay".into(), ..Default::default() }, ..Default::default() };
    let entry = crate::overlay::worlds::catalog::Entry::world(&found, None, Default::default());
    person.panels.stage.worlds.as_mut().unwrap().pick_for_test(entry);
    let status = Status { headset: true, ..Default::default() }; let _ = person.panels.world_relay(status.clone()); person.turn();
    person.press_world(WTarget::Join, &status);
    person.turns_until("instance chooser picture", |p| matches!(&p.panels.stage.presented_scene, Some(super::page_painter::Scene::Worlds(s)) if s.panel.page == Page::Go));
    assert_eq!(person.panels.stage.canvas.direct_paints, 0);
    assert!(!heard.said().iter().any(|s| s.contains("InviteMe")), "opening a chooser must not invite");
    person.press(Action::Back);
    person.turns_until("detail picture after chooser", |p| matches!(&p.panels.stage.presented_scene, Some(super::page_painter::Scene::Worlds(s)) if s.panel.page == Page::Detail));
}

#[test]
fn review_new_shell_parts_build_masks_on_the_raster_owner() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::Wheel);
    let places = Zone::around(Around::Wheel).iter().map(|z| zones::in_units(*z)).collect();
    person.panels.set_open(person.around, places, &person.snap);
    assert!(person.panels.list.iter().filter(|p| p.zone.ring().is_some()).all(|p| p.mask.is_none()));
    person.turns_until("ring masks with their pictures", |p| p.panels.list.iter().filter(|p| p.zone.ring().is_some()).all(|p| p.painted && p.mask.is_some()));
    assert!(person.panels.list.iter().all(|p| p.canvas.direct_paints == 0));
}
#[test]
fn review_invalidated_pictures_are_retired_one_pair_per_input_turn() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(3);
    for sheet in [Sheet::Settings, Sheet::Tracking, Sheet::Mics] {
        person.panels.open_sheet(sheet, "", &person.snap);
        person.turns_until("cached picture", |p| p.panels.stage.cache.iter().any(|f| f.sheet == sheet) && !p.panels.stage.painter.busy());
    }
    assert_eq!(person.panels.stage.cache.len(), 3);
    person.panels.paint_all_again();
    assert!(person.panels.stage.cache.is_empty(), "old look/language pictures cannot be restored");
    assert_eq!(person.panels.stage.retired.len(), 3);
    person.panels.follow(&person.snap, 0);
    assert_eq!(person.panels.stage.retired.len(), 2, "free one pair, not the whole cache on the input thread");
}

#[test]
fn review_the_worker_publishes_the_complete_sheet_and_matching_geometry() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(3);
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    person.turns_until("complete worker sheet", |p| p.panels.stage.sheet_picture.is_some());
    let picture = person.panels.take_sheet_picture().unwrap();
    let back = person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap();
    let page = person.panels.takeover.as_ref().unwrap();
    let rendered = person.panels.stage.cache.iter().find(|f| f.sheet == Sheet::Settings).unwrap();
    let (page_pixels, head_pixels) = rendered.apart.as_ref().unwrap();
    assert_eq!(picture.pixels.as_slice(), super::vr::compose_sheet(head_pixels, back.px, page_pixels, page.px, picture.top));
    let mut sheet = super::vr::SheetPicture::default(); let original = picture.pixels.clone(); let size = picture.px;
    let row = size[0] as usize * 4 * picture.top as usize;
    sheet.adopt(picture);
    assert_eq!(sheet.pixels().as_ptr(), original.as_ptr(), "input adopts the worker allocation without pixel work");
    assert_eq!(sheet.changed, Some([0,0,size[0],size[1]]), "a first picture is handed on whole");
    assert_eq!(page.pixels().as_ptr(), original[row..].as_ptr(), "the page shows its rows of the one picture, without a copy");
    assert_eq!(page.pixels().len(), page.px[0] as usize * page.px[1] as usize * 4);
    assert_eq!(back.pixels().as_ptr(), original.as_ptr(), "and so does the head");
    // DOV-2: the sheet once, not three times.
    assert_eq!(rendered.bytes(), size[0] as usize * size[1] as usize * 4);
    assert_eq!(page.items, super::panels::sheet_items(Sheet::Settings, &page.displayed.as_ref().unwrap()));
}
/// DOV-3, VRR-21: a pointer moving over a page in the headset made four whole copies of the sheet and handed all 5 MB of it to SteamVR. Now what one repaint changes is what is
/// handed on; put together, the parts handed on are the sheet, to the last bit, in both looks, with a page left and come back to, and with a picture the hand-over missed.
#[test]
fn a_page_repainted_hands_on_only_what_changed() {
    use orbiters_core::settings::MenuLook;
    for look in [MenuLook::Modern, MenuLook::Retro] {
        let mut person = Person::new();
        person.panels.stage.async_pages = true;
        let mut snap = (*person.snap).clone();
        snap.settings.orbit.theme = look;
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        // What SteamVR holds, from the parts handed on alone.
        let mut sheet = super::vr::SheetPicture::default();
        let mut held: Vec<u8> = Vec::new();
        let mut handed: Vec<(String, u64)> = Vec::new();
        let mut take = |person: &mut Person, what: &str, miss: bool| {
            let began = Instant::now();
            loop {
                person.turn();
                if let Some(picture) = person.panels.take_sheet_picture() {
                    sheet.adopt(picture);
                    if let Some(part) = (!miss).then(|| sheet.changed.take()).flatten() {
                        held.resize(sheet.pixels().len(), 0);
                        for y in part[1]..part[3] {
                            let (a, b) = (((y * sheet.px[0] + part[0]) * 4) as usize, ((y * sheet.px[0] + part[2]) * 4) as usize);
                            held[a..b].copy_from_slice(&sheet.pixels()[a..b]);
                        }
                        handed.push((what.to_string(), (part[2] - part[0]) as u64 * (part[3] - part[1]) as u64 * 4));
                    }
                }
                let still = !person.panels.stage.painter.busy() && !person.panels.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted) && !person.panels.list.iter().any(|p| p.zone == Zone::SheetBack && p.dirty);
                if still { break; }
                assert!(began.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(2));
            }
            if !miss { assert!(held == sheet.pixels(), "{look:?}, {what}: what was handed on is the sheet"); }
        };
        person.panels.open_sheet(Sheet::Settings, "", &person.snap);
        take(&mut person, "open", false);
        let targets: Vec<egui::Pos2> = person.panels.takeover.as_ref().unwrap().items.iter().map(|i| i.rect.center()).take(6).collect();
        let page = person.panels.list.len();
        for (n, at) in targets.iter().enumerate() {
            person.panels.hover(Some((page, *at)));
            take(&mut person, "point", n == 2);
        }
        person.panels.hover(None);
        take(&mut person, "point away", false);
        person.panels.open_sheet(Sheet::Tracking, "", &person.snap);
        take(&mut person, "another page", false);
        person.panels.open_sheet(Sheet::Settings, "", &person.snap);
        take(&mut person, "back", false);
        person.panels.hover(Some((page, targets[0])));
        take(&mut person, "point after back", false);
        let whole = handed.iter().find(|h| h.0 == "open").unwrap().1;
        let points: Vec<u64> = handed.iter().filter(|h| h.0 == "point").map(|h| h.1).collect();
        println!("{look:?}: {whole} bytes handed on for a first picture; for a repaint of what is pointed at: {points:?}; all: {handed:?}");
        assert!(points.len() >= 4, "{points:?}");
        // What is pointed at and what was: the rectangle around both, which in the retro look's tiles can span a column.
        let mut sorted = points.clone();
        sorted.sort();
        assert!(sorted[sorted.len() / 2] < whole / 10 && points.iter().all(|p| *p < whole / 2), "{look:?}: {points:?} of {whole}");
    }
}

/// DOV-2: the pictures of pages lately seen stay within their budget, the oldest going first, whatever number of pages is opened.
#[test]
fn pages_lately_seen_are_kept_within_their_bytes() {
    let mut person = Person::new();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    for (n, sheet) in [Sheet::Settings, Sheet::Tracking, Sheet::Mics, Sheet::Booster, Sheet::All, Sheet::Social, Sheet::Translate, Sheet::Pictures, Sheet::Results, Sheet::Instances, Sheet::Settings, Sheet::Tracking].into_iter().enumerate() {
        person.panels.open_sheet(sheet, "", &person.snap);
        person.turns_until(&format!("{sheet:?}'s picture"), |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted && !p.dirty) && !p.panels.stage.painter.busy());
        let held: usize = person.panels.stage.cache.iter().map(|f| f.bytes()).sum();
        assert!(held <= super::PAGES_HOLD, "page {n}: {held}");
    }
    let each: Vec<usize> = person.panels.stage.cache.iter().map(|f| f.bytes()).collect();
    println!("{} pages kept, {} bytes", each.len(), each.iter().sum::<usize>());
    assert!(each.len() >= 8, "Back through the last eight pages shows them at once: {each:?}");
}

#[test]
fn review_a_camera_bar_for_a_previous_url_cannot_act_on_the_new_page() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::Camera);
    Arc::make_mut(&mut person.snap).camera_open_said = Some(true);
    person.panels.web = Some(super::camera_web::CameraWeb::open("https://orbiters.cc/a"));
    person.turns_until("camera bar A", |p| p.find(Action::WebClose).is_some());
    person.panels.web.as_mut().unwrap().url = "https://orbiters.cc/b".into();
    let at = person.find(Action::WebClose).unwrap(); person.panels.hover(Some(at)); person.panels.press(&person.snap); person.panels.release();
    assert_eq!(person.panels.web.as_ref().map(|w| w.url.as_str()), Some("https://orbiters.cc/b"), "the old bar must not close a different page");
    person.turns_until("camera bar B", |p| p.panels.list.iter().find(|p| p.zone == Zone::CameraWebBar).is_some_and(|p| p.displayed.as_ref().and_then(|f| f.camera.web.as_ref()).is_some_and(|w| w.url == "https://orbiters.cc/b")));
    let at = person.find(Action::WebClose).unwrap(); person.panels.hover(Some(at)); person.panels.press(&person.snap);
    assert!(person.panels.web.is_none(), "the current bar still closes its own page");
}

#[test]
fn review_accepted_worker_pictures_consume_the_opening_flag_and_keep_the_atlas() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(3);
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    person.turns_until("first picture", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
    person.panels.close_sheet(); person.turns(2);
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    person.turns_until("reopened picture", |p| p.panels.list.iter().find(|p| p.zone == Zone::SheetBack).is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
    let header = person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap();
    let atlas = header.canvas.id;
    assert!(!header.again && !person.panels.takeover.as_ref().unwrap().again, "a published picture has completed the new opening");
    person.panels.paint_all_again();
    assert_eq!(person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap().canvas.id, atlas, "an already painted header must keep its atlas through a color repaint");
}

#[test]
fn review_cached_header_pixels_do_not_claim_a_new_context_has_fonts() {
    let mut person = Person::new(); person.panels.stage.async_pages = true; person.around = Some(Around::QuickMenu); person.turns(3);
    person.panels.open_sheet(Sheet::Settings, "", &person.snap);
    person.turns_until("original header", |p| p.panels.takeover.as_ref().is_some_and(|p| p.painted) && !p.panels.stage.painter.busy());
    let old_id = person.panels.stage.cache.iter().find(|f| f.sheet == Sheet::Settings).unwrap().header_spec.as_ref().unwrap().canvas_id;
    person.panels.close_sheet();
    person.turns_until("closed header", |p| !p.panels.list.iter().any(|p| p.zone == Zone::SheetBack) && !p.panels.stage.painter.busy());
    person.panels.rested.retain(|p| p.panel.zone != Zone::SheetBack);
    let (at, go) = person.panels.stage.painter.hold_next();
    person.panels.open_sheet(Sheet::Settings, "", &person.snap); person.turn();
    at.recv_timeout(Duration::from_secs(10)).unwrap();
    let header = person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap();
    let id = header.canvas.id;
    assert_ne!(id, old_id);
    assert!(header.painted, "the old valid picture is immediately visible");
    assert!(!header.canvas.ran, "cached pixels do not initialize a different context's fonts");
    assert_eq!(header.canvas.atlas_bytes(), 0);
    go.send(()).unwrap();
    person.turns_until("new header fonts", |p| p.panels.list.iter().find(|p| p.zone == Zone::SheetBack).is_some_and(|p| p.canvas.ran) && !p.panels.stage.painter.busy());
    assert!(person.panels.list.iter().find(|p| p.zone == Zone::SheetBack).unwrap().canvas.atlas_bytes() > 0);
}

/// Enzo, 2026-11-13, in the headset: "When switching from page to page, there is 1 or a few frame where no page is visible, it breaks the flow". Every way of going from a
/// page to another (a head tab, a side tile, a card, Back) keeps the page left SEEN on the sheet until the next page's first picture is ready, and nothing on that old
/// picture answers a pointer meanwhile. The worker is held so that those frames are many, as on a busy computer; `vr::part_shows` is what `OrbitVr::show` hides by.
#[test]
fn switching_pages_never_shows_no_page() {
    let mut person = Person::new();
    person.panels.stage.async_pages = true;
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    fn sheet_seen(p: &Person) -> bool {
        p.panels.list.iter().find(|x| x.zone == Zone::SheetBack).is_some_and(|x| super::vr::part_shows(x) && !x.pixels().is_empty())
    }
    fn settled(p: &Person) -> bool {
        sheet_seen(p) && p.panels.takeover.as_ref().is_some_and(|t| t.painted && !t.dirty) && !p.panels.stage.painter.busy()
    }
    person.press(Action::Pictures);
    person.turns_until("Pictures shown", settled);
    // How each switch is pressed: on the sheet's head (its tabs, Back), on the wing beside it, or on the page (All tools' cards).
    let head = |z: Zone| z == Zone::SheetBack;
    let wing = |z: Zone| Zone::WING.contains(&z);
    let page = |z: Zone| z == Zone::Takeover;
    let ways: [(&str, &dyn Fn(Zone) -> bool, Action, Option<Sheet>); 5] = [
        ("a head tab", &head, Action::Page(Target::YouTube), None),
        ("a side tile", &wing, Action::Page(Target::Instances), Some(Sheet::Instances)),
        ("All tools' head tab", &head, Action::All, Some(Sheet::All)),
        ("a card on All tools", &page, Action::Settings, Some(Sheet::Settings)),
        ("Back", &head, Action::Back, Some(Sheet::All)),
    ];
    for (way, on, action, expected) in ways {
        // Each a first visit: no kept picture of it to show at once.
        person.panels.stage.cache.clear();
        let was = person.panels.facts.sheet;
        let (part, at) = person.panels.all().enumerate().find_map(|(i, p)| on(p.zone).then(|| p.items.iter().find(|it| it.action == action).map(|it| (i, it.rect.center()))).flatten()).unwrap_or_else(|| panic!("{way}: nothing does {action:?} from {was:?}"));
        let (asked, go) = person.panels.stage.painter.hold_next();
        person.panels.hover(Some((part, at)));
        person.turn();
        person.panels.press(&person.snap.clone());
        person.panels.release();
        if let Some(late) = person.panels.pressed_late.take() { person.panels.act(late, &person.snap.clone(), &mut super::Pressed::default()); }
        person.panels.hover(None);
        let to = person.panels.facts.sheet;
        assert!(to.is_some() && to != was && expected.is_none_or(|e| to == Some(e)), "{way}: {action:?} from {was:?} went to {to:?}");
        // Until the worker has painted the next page, the one left shows, pointed at or not, and nothing of it is pointable.
        let began = Instant::now();
        while asked.try_recv().is_err() {
            assert!(began.elapsed() < Duration::from_secs(10), "{way}: the next page was never asked for");
            person.turn();
            assert!(sheet_seen(&person), "{way}: no page shown while the next is asked for");
        }
        for _ in 0..6 {
            person.turn();
            assert!(sheet_seen(&person), "{way}: no page shown while the next one is painted");
            let back = person.panels.list.iter().position(|x| x.zone == Zone::SheetBack).unwrap();
            let middle = (person.panels.list[back].logical / 2.0).to_pos2();
            person.panels.hover(Some((back, middle)));
            person.panels.hover(Some((person.panels.list.len(), egui::pos2(512.0, 300.0))));
            assert!(person.panels.takeover.as_ref().unwrap().hover.is_none() && person.panels.list[back].hover.is_none(), "{way}: the page left answers a pointer");
            person.panels.hover(None);
        }
        go.send(()).unwrap();
        person.turns_until("the next page shown", |p| { assert!(sheet_seen(p), "no page shown as the next one comes"); settled(p) && p.panels.stage.presented.as_ref().is_some_and(|(_, f, _)| f.sheet == to) });
    }
}

/// Batch 1202 round 4. Enzo, in the headset: "I tried to change the scale of the UI in the settings and it made the page crash for a bit where all the pages had no
/// UI except some pictures in the 'All tools' one. Yeah every time I change the scale, it makes the UI half crash." The page painter made its page's canvas anew at
/// the new size for the same interface, which had sent its fonts' atlas (and in it the texel every filled shape is drawn from) whole once and only what changed
/// since: the new canvas never had it, and drew no letter and no shape. Changed again and again with a page open, every picture of the sheet shown is the sheet as
/// one opened at that size shows it, and every control on its page is painted.
#[test]
fn a_size_change_paints_every_control_of_the_page() {
    const SIZES: [f32; 3] = [1.0, 1.15, 1.3];
    const CHANGES: [f32; 6] = [1.15, 1.3, 1.0, 1.3, 1.15, 1.0];
    fn person_at(size: f32) -> Person {
        // The same song at the same place in every picture, whatever this computer plays: All tools' timeline is one of the controls compared.
        let mut person = Person::with_a_song();
        person.panels.stage.async_pages = true;
        person.around = Some(Around::QuickMenu);
        person.sheet_size = size;
        person.turns(3);
        person
    }
    /// The sheet's one picture (its head with its page) as it shows, its size, and where its page's controls lie on it.
    fn shown(p: &Person) -> Option<([u32; 2], Vec<u8>, Vec<(Action, [u32; 4])>)> {
        let back = p.panels.list.iter().find(|x| x.zone == Zone::SheetBack).filter(|x| super::vr::part_shows(x) && !x.pixels().is_empty())?;
        let page = p.panels.takeover.as_ref()?;
        let top = super::vr::page_row(back, page)?;
        let scale = page.px[0] as f32 / page.logical.x;
        let at = |v: f32, most: u32| ((v * scale).round().max(0.0) as u32).min(most);
        let controls = page.items.iter().map(|item| (item.action, [at(item.rect.min.x, page.px[0]), top + at(item.rect.min.y, page.px[1]), at(item.rect.max.x, page.px[0]), top + at(item.rect.max.y, page.px[1])])).collect();
        Some((back.px, back.pixels().to_vec(), controls))
    }
    fn settled(p: &Person) -> bool {
        shown(p).is_some() && p.panels.takeover.as_ref().is_some_and(|t| t.painted && !t.dirty) && !p.panels.stage.painter.busy()
            && p.panels.stage.presented.as_ref().is_some_and(|(_, f, _)| f.sheet == p.panels.facts.sheet)
    }
    /// How many pixels of `area` are unlike in `a` and `b` (more than a few levels apart: where a letter lies in the atlas moves its edges a level or two), of how many.
    fn unlike(a: &[u8], b: &[u8], width: u32, area: [u32; 4]) -> (usize, usize) {
        let (mut n, mut all) = (0, 0);
        for y in area[1]..area[3] {
            for x in area[0]..area[2] {
                let i = ((y * width + x) * 4) as usize;
                all += 1;
                n += usize::from((0..4).any(|c| a[i + c].abs_diff(b[i + c]) > 40));
            }
        }
        (n, all)
    }
    for sheet in [Sheet::Settings, Sheet::All] {
        // What a sheet opened at each size shows.
        let expected: Vec<([u32; 2], Vec<u8>)> = SIZES.iter().map(|size| {
            let mut person = person_at(*size);
            person.panels.open_sheet(sheet, "", &person.snap.clone());
            person.turns_until("the sheet opened at its size", settled);
            person.turns_until_at_rest("the sheet opened at its size");
            let (px, pixels, _) = shown(&person).unwrap();
            assert!(pixels.chunks_exact(4).filter(|p| p[3] != 0).count() > pixels.len() / 8, "{sheet:?} at {size}: the sheet opened shows");
            (px, pixels)
        }).collect();
        let mut person = person_at(1.0);
        person.panels.open_sheet(sheet, "", &person.snap.clone());
        person.turns_until("the sheet opened", settled);
        person.turns_until_at_rest("the sheet opened");
        for size in CHANGES {
            person.sheet_size = size;
            let want = expected[SIZES.iter().position(|s| *s == size).unwrap()].0;
            let began = Instant::now();
            loop {
                person.turn();
                // Whatever shows meanwhile is a whole sheet of a size there is: the one before, or the new one.
                if let Some((px, pixels, _)) = shown(&person) {
                    let (_, like) = expected.iter().find(|(p, _)| *p == px).unwrap_or_else(|| panic!("{sheet:?} to {size}: a sheet of {px:?} shown"));
                    let (n, all) = unlike(&pixels, like, px[0], [0, 0, px[0], px[1]]);
                    assert!(n * 500 < all, "{sheet:?} to {size}: a sheet of {px:?} shown with {n} of its {all} pixels unlike the sheet opened at that size");
                }
                if settled(&person) && shown(&person).is_some_and(|(px, _, _)| px == want) {
                    break;
                }
                assert!(began.elapsed() < Duration::from_secs(20), "{sheet:?} to {size}: the sheet at its new size never showed");
                std::thread::sleep(Duration::from_millis(2));
            }
            person.turns_until_at_rest("the sheet at its new size");
            let (px, pixels, controls) = shown(&person).unwrap();
            let (_, like) = expected.iter().find(|(p, _)| *p == px).unwrap();
            assert!(!controls.is_empty(), "{sheet:?} at {size}: its page has controls");
            assert!(sheet != Sheet::All || controls.iter().any(|(a, _)| *a == Action::Timeline), "All at {size}: what plays has its timeline");
            for (action, area) in controls {
                let (n, all) = unlike(&pixels, like, px[0], area);
                assert!(n * 33 < all.max(1), "{sheet:?} at {size}: {action:?} is not painted as on the sheet opened at that size ({n} of its {all} pixels unlike)");
            }
        }
    }
}

/// The beta's usage statistics follow the person through the menus: which menu, sheet and N4N0 page they are on, and what they press there, by names that
/// are the same in every language and hold nothing typed.
#[test]
fn usage_follows_the_menus_and_their_presses() {
    crate::usage::reset();
    crate::usage::set_enabled(true);
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Worlds);
    person.turns(2);
    person.press(Action::All);
    person.turns(2);
    person.press(Action::Settings);
    person.turns(3);
    person.press(Action::CloseSheet);
    person.turns(2);
    person.around = None;
    person.turns(2);
    let steps = crate::usage::take();
    crate::usage::set_enabled(false);
    let entered: Vec<(&str, Option<&str>)> = steps.iter().filter(|s| s.kind == crate::usage::Kind::Enter).map(|s| (s.screen.as_str(), s.from.as_deref())).collect();
    assert_eq!(
        entered,
        vec![("qm", None), ("qm/Worlds", Some("qm")), ("qm/All", Some("qm/Worlds")), ("qm/Settings", Some("qm/All")), ("qm", Some("qm/Settings")), ("closed", Some("qm"))],
        "{steps:?}"
    );
    let pressed: Vec<(&str, &str)> = steps.iter().filter(|s| s.kind == crate::usage::Kind::Press).map(|s| (s.screen.as_str(), s.control.as_deref().unwrap())).collect();
    assert_eq!(pressed, vec![("qm", "Worlds"), ("qm/Worlds", "All"), ("qm/All", "Settings"), ("qm/Settings", "CloseSheet")], "{steps:?}");
}

/// Opt-in, against a server under test (`ORBITERS_USAGE_API=http://127.0.0.1:4200 cargo test -- --ignored usage_reaches`): a walk through the
/// menus as a person takes it, noted by the real recorder, kept by the real spool and sent over HTTP as the app sends it.
#[test]
#[ignore]
fn usage_reaches_a_server_under_test() {
    let Ok(base) = std::env::var("ORBITERS_USAGE_API") else { return };
    let spool = crate::usage::spool::Spool::default();
    for (link, around, walk) in [
        (1, Around::QuickMenu, vec![Action::Worlds, Action::Pictures, Action::All, Action::Settings, Action::CloseSheet]),
        (2, Around::Wheel, vec![Action::Pictures, Action::All, Action::Translate, Action::CloseSheet]),
        (3, Around::QuickMenu, vec![Action::Page(Target::Instances), Action::Worlds, Action::CloseSheet]),
    ] {
        crate::usage::reset();
        crate::usage::set_enabled(true);
        spool.linked(link, crate::ipc::Role::Overlay);
        let mut person = Person::new();
        person.around = Some(around);
        person.turns(3);
        for action in walk {
            if person.find(action).is_some() {
                person.press(action);
                person.turns(2);
            }
        }
        person.around = None;
        person.turns(2);
        spool.steps(link, crate::usage::take(), true);
        spool.unlinked(link, true);
    }
    crate::usage::set_enabled(false);
    let waiting = spool.waiting().len();
    assert!(waiting > 10, "{waiting}");
    assert_eq!(spool.send(&orbiters_core::account::Api::at(&base), None), crate::usage::spool::Sent::Taken(waiting));
}

/// A person at VRChat's desktop camera (L-desk-camera): the app sees no headset, VRChat says its camera is open, the column is up beside its panel.
fn at_the_desktop_camera() -> (Person, Arc<Heard>) {
    let (mut person, heard) = Person::heard();
    let mut snap = (*person.snap).clone();
    snap.steamvr.running = false;
    snap.camera_open_said = Some(true);
    snap.worn_kit = Some(true);
    person.snap = Arc::new(snap);
    person.around = Some(Around::Camera);
    person.turns(3);
    assert!(person.panels.facts.desktop, "the desktop");
    (person, heard)
}

#[test]
fn camera_dismiss_is_a_real_hit_with_or_without_the_kit_and_leaves_vrchat_alone() {
    for kit in [Some(false), Some(true)] {
        let (mut person, heard) = Person::heard();
        person.around = Some(Around::Camera);
        let snap = Arc::make_mut(&mut person.snap);
        snap.camera_open_said = Some(true);
        snap.worn_kit = kit;
        person.turns(3);
        assert!(person.press(Action::CameraDismiss).clicked);
        assert!(person.panels.take_camera_dismissal());
        assert!(!person.panels.take_camera_dismissal());
        assert!(heard.camera.lock().unwrap().is_empty());
    }
    let (person, _) = at_the_desktop_camera();
    assert!(person.find(Action::CameraDismiss).is_none());
}

/// Enzo, 2026-11-15 (L-desk-camera): the column beside the desktop's camera panel has the headset's four tools, and each does its work with what the desktop has:
/// a 3D picture is asked for and starts once VRChat says where its camera is (the service's wait, which a second press calls off), Record records VRChat's camera,
/// the QR code makes the camera look for a code. None is a dead button.
#[test]
fn beside_the_desktop_camera_each_tool_does_its_work() {
    use orbiters_n4n0_core::menu::PhotoMode;
    let (mut person, heard) = at_the_desktop_camera();
    for action in [Action::Picture(PhotoMode::People), Action::Picture(PhotoMode::World), Action::Record, Action::CameraQr] {
        assert!(person.find(action).is_some(), "no {action:?} beside the desktop's camera");
    }
    assert!(person.press(Action::Picture(PhotoMode::People)).clicked);
    assert!(heard.said().iter().any(|c| c.starts_with("Photo3DWhenCamera")), "no 3D picture asked for: {:?}", heard.said());
    assert_eq!(person.panels.facts.picture_mode, Some(PhotoMode::People));
    assert!(person.press(Action::Record).clicked);
    assert!(person.press(Action::CameraQr).clicked);
    assert_eq!(*heard.camera.lock().unwrap(), ["record", "qr on"]);
}

/// N-length-switch (Enzo, 2026-11-16: "switch between 1, 4 and 8 sec captures directly from the overlay camera UI"): in the headset and
/// on the desktop, both 3D tiles show the length and their chip goes round 1, 4 and 8 s, saved as the Capture page's one setting; a
/// picture pressed at once after takes the length just chosen, not the one the settings had a moment before.
#[test]
fn the_camera_s_3d_tiles_show_and_change_the_pictures_length() {
    use orbiters_core::settings::Photo3dLength;
    use orbiters_n4n0_core::menu::PhotoMode;
    for desktop in [true, false] {
        let (mut person, heard) = at_the_desktop_camera();
        if !desktop {
            let mut snap = (*person.snap).clone();
            snap.steamvr.running = true;
            person.snap = Arc::new(snap);
            person.turns(3);
            assert!(!person.panels.facts.desktop);
        }
        let length_said = |heard: &Heard| heard.patches.lock().unwrap().iter().rev().find_map(|p| p.get("photo_3d").cloned());
        assert_eq!(person.panels.facts.length, Photo3dLength::Standard, "the setting's default, 4 s");
        let lengths = |person: &Person| -> Vec<Zone> { person.panels.all().filter(|p| p.items.iter().any(|i| matches!(i.action, Action::PictureLength | Action::PictureLengthSet(_)))).map(|p| p.zone).collect() };
        // In a headset (batch 1206, Enzo's drawing) the length has its own arc, a chip for each.
        let length_action = |want: Photo3dLength| if desktop { Action::PictureLength } else { Action::PictureLengthSet(want) };
        if desktop {
            assert_eq!(lengths(&person), [Zone::CameraPeople, Zone::CameraWorld], "desktop: the length is on both 3D tiles, and nowhere else");
        } else {
            assert_eq!(lengths(&person), [Zone::CameraLength], "headset: the length is on its own arc, and nowhere else");
        }
        for want in [Photo3dLength::Full, Photo3dLength::Quick, Photo3dLength::Standard] {
            assert!(person.press(length_action(want)).clicked);
            assert_eq!(person.panels.facts.length, want, "desktop {desktop}");
            assert_eq!(length_said(&heard), Some(serde_json::to_value(want).unwrap()), "desktop {desktop}: saved as the Capture page's setting");
            // The service says it back.
            let mut snap = (*person.snap).clone();
            snap.settings.photo_3d = want;
            person.snap = Arc::new(snap);
            person.turns(2);
            assert_eq!(person.panels.facts.length, want);
        }
        // 8 s chosen, and the settings have not said it back yet: the picture pressed at once still takes 8 s.
        assert!(person.press(length_action(Photo3dLength::Full)).clicked);
        assert_eq!(person.panels.facts.length, Photo3dLength::Full);
        heard.patches.lock().unwrap().clear();
        assert!(person.press(Action::Picture(PhotoMode::World)).clicked);
        assert_eq!(length_said(&heard), Some(serde_json::to_value(Photo3dLength::Full).unwrap()), "desktop {desktop}: {:?}", heard.patches.lock().unwrap());
        // No capture kit: the tile is locked, and so is its length.
        let mut snap = (*person.snap).clone();
        snap.worn_kit = Some(false);
        person.snap = Arc::new(snap);
        person.turns(3);
        assert!(lengths(&person).is_empty());
    }
}

/// A Done of lining up says what became of the place under the camera's tools: kept, or not saved and why, with what to do (batch 1207).
#[test]
fn a_done_of_lining_up_says_whether_the_place_was_kept() {
    use super::panels::{camera_words, LineUpResult};
    use orbiters_i18n::tr;
    let (mut person, _) = at_the_desktop_camera();
    person.panels.hover(None);
    person.panels.line_up_said(LineUpResult::NotSavedOverLimit);
    person.turns(3);
    let said = camera_words(&person.panels.facts).expect("words under the tools");
    assert_eq!(said.0, tr("Not saved: too far"));
    assert_eq!(said, super::panels::line_up_words(LineUpResult::NotSavedOverLimit), "what happened and what to do");
    assert_eq!(person.panels.line_up_result, Some(LineUpResult::NotSavedOverLimit));
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraCaption && p.shown), "said in the caption, no frame of its own");
    person.panels.line_up_said(LineUpResult::Saved);
    person.turns(3);
    assert_eq!(camera_words(&person.panels.facts).map(|w| w.0), Some(tr("Lined up").to_string()));
    let all = [LineUpResult::Unchanged, LineUpResult::Saved, LineUpResult::ThisOpeningOnly, LineUpResult::NotSavedOverLimit, LineUpResult::NotSavedInvalid, LineUpResult::NotSavedWriteFailed];
    let words: std::collections::HashSet<_> = all.iter().map(|r| super::panels::line_up_words(*r)).collect();
    assert_eq!(words.len(), all.len(), "each outcome says its own thing");
}

/// Waiting for VRChat to say where its camera is, the desktop's column says so under the tiles, and how to call it off; the countdown is on the tile pressed.
#[test]
fn the_desktop_camera_s_column_says_what_a_3d_picture_waits_for() {
    use super::panels::camera_words;
    use orbiters_n4n0_core::menu::PhotoMode;
    let (mut person, _) = at_the_desktop_camera();
    person.press(Action::Picture(PhotoMode::World));
    let mut snap = (*person.snap).clone();
    snap.n4n0.photo_wait = Some(orbiters_n4n0::status::PhotoWait::Move);
    person.snap = Arc::new(snap);
    person.panels.hover(None);
    person.turns(3);
    let said = camera_words(&person.panels.facts).expect("words under the tiles");
    assert_eq!(said.0, orbiters_i18n::tr("Move VRChat's camera a little"));
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraCaption && p.shown));
    let mut snap = (*person.snap).clone();
    snap.n4n0.photo_wait = None;
    snap.n4n0.photo_countdown = Some(3);
    person.snap = Arc::new(snap);
    person.turns(3);
    assert_eq!(person.panels.facts.countdown, Some(3), "the tile counts down");
}

/// Batch 1235: with nothing to tell where VRChat's camera is, its tools say what a 3D picture needs before it is pressed for.
#[test]
fn the_camera_s_tools_say_to_move_it_before_a_picture_is_pressed_for() {
    use super::panels::camera_words;
    let (mut person, _) = at_the_desktop_camera();
    let first = |person: &Person| camera_words(&person.panels.facts).map(|said| said.0);
    let move_it = Some(orbiters_i18n::tr("Move VRChat's camera a little").to_string());
    person.panels.hover(None);
    person.turns(3);
    assert_ne!(first(&person), move_it, "its place is known");
    Arc::make_mut(&mut person.snap).camera_place_unknown = true;
    person.turns(3);
    assert_eq!(first(&person), move_it);
}

/// A flight that ends with nothing in it is not "saved": the note says why there is no picture.
#[test]
fn a_3d_picture_with_nothing_in_it_is_not_said_to_be_saved() {
    use crate::state::{CaptureState, NoStrip};
    for saved in [false, true] {
        let (mut person, _) = at_the_desktop_camera();
        let capture = &mut Arc::make_mut(&mut person.snap).capture;
        (capture.photo_3d, capture.state) = (true, CaptureState::Recording);
        person.turns(2);
        let capture = &mut Arc::make_mut(&mut person.snap).capture;
        (capture.state, capture.saved, capture.no_strip) = (CaptureState::Idle, saved, (!saved).then_some(NoStrip::MaskOff));
        person.turns(2);
        let (title, line) = person.panels.facts.note.clone().expect("the end of a flight is said");
        assert_eq!(title, if saved { "3D picture saved" } else { "The 3D picture stopped" });
        assert_eq!(line == NoStrip::MaskOff.note(), !saved, "{line}");
    }
}

/// On the desktop nothing may lie on the camera's picture: a code found opens its page in the person's browser, once for that scan, and no page shows over the
/// camera. In a headset the page still opens over it (`a_code_found_beside_the_camera_opens_its_page_over_it_once`).
#[test]
fn a_code_found_beside_the_desktop_camera_opens_in_the_browser() {
    use crate::controller::camera_tools::Qr;
    let (mut person, heard) = at_the_desktop_camera();
    assert_eq!(super::panels::caption(Action::CameraQr, &person.panels.facts).map(|c| c.1), Some(orbiters_i18n::tr("Point VRChat's camera at a code: its page opens in your browser.").to_string()));
    let mut snap = (*person.snap).clone();
    snap.camera_tools.qr = Qr::Found { url: "https://orbiters.cc/w/silent-dawn".into() };
    snap.camera_tools.qr_generation = 3;
    person.snap = Arc::new(snap);
    person.turns(5);
    assert_eq!(person.panels.opened_in_browser, ["https://orbiters.cc/w/silent-dawn"], "opened once");
    assert!(person.panels.facts.camera.web.is_none(), "a page over the camera");
    assert!(!person.panels.all().any(|p| matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar)));
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("qr off"), "the scan stops once its code is found");
}

/// Batch 1215 (Enzo: "a new smaller button next to [the QR code] ... recognize the links and open them in the exact same way it does with the QR
/// Codes"): in a headset a small round button by the QR code's reads once on a press; the links read are listed over the camera with what each opens,
/// nothing opening before one is picked; the pick goes to the service, whose `Qr::Found` opens the page over the camera as a code's does; the close
/// puts the list away; the camera closing takes everything away.
#[test]
fn the_camera_s_links_button_lists_what_it_read_and_opens_a_pick_as_a_code() {
    use crate::controller::camera_tools::{Links, Qr};
    use orbiters_n4n0_core::links::ReadLink;
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::Camera);
    let set = |person: &mut Person, change: &dyn Fn(&mut Snapshot)| {
        let mut snap = (*person.snap).clone();
        change(&mut snap);
        person.snap = Arc::new(snap);
    };
    set(&mut person, &|s| s.camera_open_said = Some(true));
    person.turns(3);
    let qr = person.panels.all().find(|p| p.zone == Zone::CameraQr && p.shown).map(|p| p.placed.rect).expect("the QR code's button");
    let links = person.panels.all().find(|p| p.zone == Zone::CameraLinks && p.shown).map(|p| p.placed.rect).expect("the Links button");
    assert!(links.width() < qr.width() && links.height() < qr.height(), "smaller than the QR code's: {links:?} {qr:?}");
    assert!(links.center().distance(qr.center()) < 1.6 * qr.width(), "beside the QR code's");
    assert!(person.press(Action::CameraLinks).clicked);
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("links on"));
    set(&mut person, &|s| s.camera_tools.links = Links::Reading);
    person.turns(3);
    assert_eq!(super::panels::camera_words(&super::panels::Facts { pointed: None, ..person.panels.facts.clone() }).map(|w| w.0), Some(orbiters_i18n::tr("Reading the text in view…").to_string()));
    let found = vec![
        ReadLink { url: "https://discord.gg/abc".into(), read: "discord.gg/abc".into() },
        ReadLink { url: "https://orbiters.cc/w/silent-dawn".into(), read: "https://orbiters.cc/w/silent-dawn".into() },
    ];
    set(&mut person, &|s| { s.camera_tools.links = Links::Found(found.clone()); s.camera_tools.links_generation = 2; });
    person.turns(3);
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraLinkList && p.shown), "the links read are listed");
    assert!(person.panels.web.is_none() && person.panels.facts.camera.web.is_none(), "nothing opens before a pick");
    assert!(person.find(Action::CameraLinkOpen(0)).is_some() && person.find(Action::CameraLinkOpen(1)).is_some());
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraQr && p.shown), "the list takes the cluster's place over the camera");
    let said = super::panels::caption(Action::CameraLinkOpen(0), &person.panels.facts).expect("a pointed row says what opens");
    assert_eq!(said.0, "discord.gg/abc");
    assert!(said.1.contains("https://discord.gg/abc"), "{said:?}");
    person.press(Action::CameraLinkOpen(0));
    person.turns(2);
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("open https://discord.gg/abc"), "the pick goes to the service");
    // The service opens it as a code's link: the page over the camera, the list gone.
    set(&mut person, &|s| { s.camera_tools.links = Links::Off; s.camera_tools.links_generation = 3; s.camera_tools.qr = Qr::Found { url: "https://discord.gg/abc".into() }; s.camera_tools.qr_generation = 5; });
    person.turns(3);
    assert_eq!(person.panels.web.as_ref().map(|w| w.asked.as_str()), Some("https://discord.gg/abc"), "opened over the camera as a QR code's page");
    assert!(!person.panels.all().any(|p| p.zone == Zone::CameraLinkList && p.shown));
    // Read again, then put away with its close.
    person.press(Action::WebClose);
    set(&mut person, &|s| { s.camera_tools.links = Links::Found(found.clone()); s.camera_tools.links_generation = 4; });
    person.turns(3);
    person.press(Action::CameraLinksClose);
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("links off"));
    // Nothing read: said, briefly (the service puts it back after `LINKS_SAID_FOR`).
    set(&mut person, &|s| s.camera_tools.links = Links::NoLink { lines: 3 });
    person.turns(3);
    assert_eq!(super::panels::camera_words(&super::panels::Facts { pointed: None, ..person.panels.facts.clone() }).map(|w| w.0), Some(orbiters_i18n::tr("No link in view").to_string()));
    set(&mut person, &|s| s.camera_tools.links = Links::NoLink { lines: 0 });
    person.turns(3);
    assert_eq!(super::panels::camera_words(&super::panels::Facts { pointed: None, ..person.panels.facts.clone() }).map(|w| w.0), Some(orbiters_i18n::tr("No text in view").to_string()));
}

/// Batch 1237: on an avatar without N4N0 the QR code button reads the pictures taken, and says so before and while it does; the code's site is
/// listed as a link read is, with where the picture goes and "Keep the picture", which goes to the service; once it cannot be kept, only the words stay.
#[test]
fn a_code_in_a_picture_is_offered_with_its_picture_s_way() {
    use crate::controller::camera_tools::{ByPicture, Fate, Links, Qr, ScannedPicture};
    use orbiters_n4n0_core::links::ReadLink;
    let headset = || { let (mut person, heard) = Person::heard(); person.around = Some(Around::Camera); (person, heard) };
    for desktop in [false, true] {
        let (mut person, heard) = if desktop { at_the_desktop_camera() } else { headset() };
        let set = |person: &mut Person, change: &dyn Fn(&mut Snapshot)| {
            let mut snap = (*person.snap).clone();
            change(&mut snap);
            person.snap = Arc::new(snap);
            person.turns(3);
        };
        let said = |person: &Person| super::panels::camera_words(&super::panels::Facts { pointed: None, ..person.panels.facts.clone() }).map(|w| w.0);
        set(&mut person, &|s| { s.camera_open_said = Some(true); s.worn_kit = Some(false); });
        let caption = |person: &Person| super::panels::caption(Action::CameraQr, &person.panels.facts).unwrap().1;
        // Held back, the button says and does what it did before: a second press stops the scan.
        assert!(!caption(&person).contains(orbiters_i18n::tr("Recycle Bin")), "{}", caption(&person));
        set(&mut person, &|s| s.camera_tools.qr = Qr::Looking);
        assert_eq!(caption(&person), orbiters_i18n::tr("The camera goes back to being only a camera."));
        assert!(person.press(Action::CameraQr).clicked);
        assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("qr off"));
        crate::controller::camera_tools::TEST_PICTURES.set(true);
        set(&mut person, &|s| s.camera_tools.qr = Qr::Off);
        assert_eq!(caption(&person).contains(orbiters_i18n::tr("Recycle Bin")), cfg!(windows), "said before the press");
        // Live first, as ever; a press while it looks takes a picture.
        set(&mut person, &|s| { s.camera_tools.qr = Qr::Looking; s.camera_tools.qr_pictures = true; });
        assert_eq!(said(&person).as_deref(), Some(orbiters_i18n::tr("Looking for a QR code…")));
        set(&mut person, &|s| s.camera_tools.qr = Qr::Pictures(ByPicture::Take));
        assert_eq!(said(&person).as_deref(), Some(orbiters_i18n::tr("Take a picture of the code")));
        assert!(person.press(Action::CameraQr).clicked);
        assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("picture"), "a second press takes one");
        // A scan that reads no pictures is stopped by it, as before.
        set(&mut person, &|s| { s.camera_tools.qr = Qr::Looking; s.camera_tools.qr_pictures = false; });
        assert!(person.press(Action::CameraQr).clicked);
        assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("qr off"));
        set(&mut person, &|s| {
            s.camera_tools.qr = Qr::Off;
            s.camera_tools.links = Links::Found(vec![ReadLink { url: "https://orbiters.cc/w/a".into(), read: "orbiters.cc".into() }]);
            s.camera_tools.links_generation = 1;
            s.camera_tools.picture = Some(ScannedPicture { id: 7, fate: Fate::Going });
        });
        assert!(person.panels.web.is_none() && person.panels.opened_in_browser.is_empty(), "nothing opens by itself");
        assert!(person.find(Action::CameraLinkOpen(0)).is_some());
        assert_eq!(said(&person).as_deref(), Some(orbiters_i18n::tr("QR code found")));
        assert!(person.press(Action::CameraPictureKeep).clicked);
        assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("keep 7"));
        for fate in [Fate::Kept, Fate::InTheBin, Fate::Stays, Fate::Moving] {
            set(&mut person, &|s| s.camera_tools.picture = Some(ScannedPicture { id: 7, fate }));
            assert!(person.find(Action::CameraPictureKeep).is_none(), "{fate:?}: nothing to choose any more");
            assert!(person.find(Action::CameraLinkOpen(0)).is_some());
        }
        crate::controller::camera_tools::TEST_PICTURES.set(false);
    }
}

/// Batch 1215, on the desktop (Enzo: "Don't put the link detection button in the QRcode one, but next to it"): the Links button is a tile of its
/// own under the QR code's, nothing else on the QR code's tile; the list stands right of the
/// panel, never on its picture; a pick opens in the browser once, as a code's page does there.
#[test]
fn on_the_desktop_the_links_tile_is_under_the_qr_code_s_and_a_pick_opens_in_the_browser() {
    use crate::controller::camera_tools::{Links, Qr};
    use orbiters_n4n0_core::links::ReadLink;
    let (mut person, heard) = at_the_desktop_camera();
    // Where it lies on the screen, and that nothing else does, is the zones' (`on_the_desktop_the_camera_s_column_is_left_of_its_panel_and_clear_of_vrchat_s_parts`).
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraLinks && p.shown), "the Links tile");
    let qr_part = person.panels.all().find(|p| p.zone == Zone::CameraQr && p.shown).expect("the QR code's tile");
    assert!(qr_part.items.iter().all(|i| i.action == Action::CameraQr), "nothing else on the QR code's tile");
    assert!(person.press(Action::CameraLinks).clicked);
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("links on"), "the tile took the press");
    let mut snap = (*person.snap).clone();
    snap.camera_tools.links = Links::NoLink { lines: 2 };
    snap.camera_tools.links_generation = 1;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraCaption && p.shown), "the words say no link was found");
    let mut snap = (*person.snap).clone();
    snap.camera_tools.links = Links::Found(vec![ReadLink { url: "https://vrc.group/ORBT.1234".into(), read: "vrc.group/ORBT.1234".into() }]);
    snap.camera_tools.links_generation = 2;
    person.snap = Arc::new(snap);
    person.turns(3);
    assert!(person.panels.all().any(|p| p.zone == Zone::CameraLinkList && p.shown), "the list beside the panel");
    assert!(person.panels.opened_in_browser.is_empty(), "nothing opens before a pick");
    person.press(Action::CameraLinkOpen(0));
    assert_eq!(heard.camera.lock().unwrap().last().map(String::as_str), Some("open https://vrc.group/ORBT.1234"));
    let mut snap = (*person.snap).clone();
    snap.camera_tools.links = Links::Off;
    snap.camera_tools.qr = Qr::Found { url: "https://vrc.group/ORBT.1234".into() };
    snap.camera_tools.qr_generation = 7;
    person.snap = Arc::new(snap);
    person.turns(5);
    assert_eq!(person.panels.opened_in_browser, ["https://vrc.group/ORBT.1234"], "opened once, as a code's page");
}

/// Enzo, 2026-11-16: "I would like to be able to grab the volume slider like for the timeline position slider." Now playing's level is grabbed where pressed, follows
/// the pointer while held (even off the bar, past its ends), sets the volume as it goes and where it is let go: the playing app's (the computer's where apps have
/// none), the same setting as its minus and plus.
#[test]
fn now_playing_s_volume_is_grabbed_and_dragged_as_its_timeline_is() {
    use orbiters_n4n0_core::menu::PlayingVolume;
    let mut person = Person::with_a_song();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns_until("Now playing's volume", |p| p.find(Action::VolumeBar).is_some());
    let (part, at) = person.find(Action::VolumeBar).unwrap();
    let grab = person.panels.all().nth(part).unwrap().items.iter().find(|i| i.action == Action::VolumeBar).unwrap().rect;
    let x = |f: f32| grab.left() + 13.0 + (grab.width() - 26.0) * f;
    let level = |p: &Person| match p.panels.stage.host.menu.playing_volume() {
        Some(PlayingVolume::App(v) | PlayingVolume::Computer(v)) => v.percent,
        other => panic!("{other:?}"),
    };
    assert_eq!(level(&person), 40);
    // Grabbed near its left: set there at once.
    person.panels.hover(Some((part, egui::pos2(x(0.1), at.y))));
    person.turn();
    let snap = person.snap.clone();
    person.panels.press(&snap);
    person.turn();
    assert_eq!(level(&person), 10);
    // Dragged right, the hand drifting off the bar and past its end: it follows, set as it goes.
    for (f, dy) in [(0.5, 10.0), (0.8, 30.0), (1.4, 30.0)] {
        std::thread::sleep(super::VOLUME_EVERY);
        person.panels.hover(Some((part, egui::pos2(x(f), at.y + dy))));
        person.turn();
    }
    assert_eq!(person.panels.facts.volume.map(|v| v.0), Some(100), "shown where it is held");
    assert_eq!(level(&person), 100);
    // Let go a little back: where it was let go, and no longer held.
    person.panels.hover(Some((part, egui::pos2(x(0.6), at.y))));
    person.turn();
    person.panels.release();
    person.turn();
    assert_eq!(level(&person), 60);
    assert!(person.panels.volume_held.is_none());
    // Pointing at it again without a press moves nothing.
    person.panels.hover(Some((part, egui::pos2(x(0.2), at.y))));
    person.turns(2);
    assert_eq!(level(&person), 60);
}

/// Enzo, 2026-11-16: "a very easy way to disable the conversation / AI assistant feature of N4N0 from the overlay ... with a little switch on
/// the corner of the feature tile". Through the hand: the switch on Ask N4N0's corner asks N4N0 to turn its assistant off and shows it off
/// at once, opening nothing; the rest of the tile still opens Ask N4N0, whose button then offers to turn it on again, and does.
#[test]
fn ask_n4n0_s_switch_turns_the_assistant_off_and_its_page_on_again() {
    use super::panels::TalkNow;
    let (mut person, heard) = Person::heard();
    let set = |person: &mut Person, on: bool| {
        let mut snap = (*person.snap).clone();
        snap.settings.n4n0.enabled = true;
        snap.settings.n4n0.assistant = on;
        person.snap = Arc::new(snap);
        person.turns(2);
    };
    set(&mut person, true);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert!(!person.panels.facts.assistant_off);
    person.press(Action::AssistantSwitch);
    assert!(heard.said().iter().any(|c| c.contains("Assistant") && c.contains("false")), "asked of N4N0: {:?}", heard.said());
    assert!(person.panels.facts.assistant_off, "off at once, before the settings say it");
    // (In a headset the switch is on N4N0's conversation in Social since batch 1202: what is open stays, Ask N4N0's page does not open.)
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social), "the switch opens nothing else: N4N0's conversation stays");
    // N4N0 saved it: still off, and it stays so.
    set(&mut person, false);
    assert!(person.panels.facts.assistant_off);
    // Ask N4N0 is that very conversation (batch 1202; its lit tab pressed again would close it, as every tab does): it says the
    // assistant is off and how to have it back.
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social));
    assert!(super::panels::tool_is_open(&person.panels.facts, Action::Social), "the Socials tab is lit on it");
    assert!(super::panels::tool_is_open(&person.panels.facts, Action::Talk), "N4N0's assistant conversation is open");
    assert_eq!(person.panels.facts.talk, TalkNow::AssistantOff);
    let before = heard.said().len();
    person.press(Action::TalkToggle);
    let said = heard.said()[before..].to_vec();
    assert!(said.iter().any(|c| c.contains("Assistant") && c.contains("true")), "turned on again: {said:?}");
    assert!(!said.iter().any(|c| c.contains("AskTalk")), "nothing listened to by that press");
    assert!(!person.panels.facts.assistant_off);
}

/// Batch 1129 I, round 2: the cards under an answer on Ask N4N0's page do, with a press, what that thing's own place does:
/// a friend's profile over Home for the VRChat account on show, an avatar worn for it; nothing without a press.
#[test]
fn the_ask_page_s_cards_open_a_profile_and_wear_an_avatar_for_the_account_on_show() {
    use orbiters_n4n0::cited::Cited;
    use orbiters_n4n0::status::{N4n0Line, N4n0Who, VoiceReadiness};
    let (mut person, heard) = Person::heard();
    let me = "usr_0a1b2c3d-0000-4000-8000-0000000000ff";
    let mut snap = (*person.snap).clone();
    snap.settings.n4n0.enabled = true;
    snap.n4n0.voice.readiness = VoiceReadiness::Ready;
    snap.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: me.into(), name: "me".into() };
    let refs = vec![
        Cited::User { id: "usr_0a1b2c3d-0000-4000-8000-0000000000a1".into(), name: "Pebble".into() },
        Cited::Avatar { id: "avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd".into(), name: "Fox Hoodie".into(), picture: None, from: None },
    ];
    snap.n4n0.lines = vec![
        N4n0Line { who: N4n0Who::You, text: "Pebble?".into(), at_ms: 1, streaming: false, refs: Vec::new() },
        N4n0Line { who: N4n0Who::N4n0, text: "Pebble wears Fox Hoodie.".into(), at_ms: 2, streaming: false, refs },
    ]
    .into();
    person.snap = Arc::new(snap);
    person.around = Some(Around::QuickMenu);
    person.turns(5);
    person.press(Action::Talk);
    person.turns_until("the cards' buttons", |p| p.find(Action::TalkCard(1, 1)).is_some());
    assert!(heard.launched.lock().unwrap().is_empty() && heard.worn.lock().unwrap().is_empty(), "nothing without a press");
    person.press(Action::TalkCard(1, 0));
    let launched = heard.launched.lock().unwrap().clone();
    assert!(
        matches!(launched.as_slice(), [orbiters_core::launcher::Action::As { account, action }] if account == me && matches!(&**action, orbiters_core::launcher::Action::OpenProfile { id } if id.ends_with("a1"))),
        "{launched:?}"
    );
    assert_eq!(heard.pages.lock().unwrap().as_slice(), ["page:Home".to_string()]);
    person.press(Action::TalkCard(1, 1));
    assert_eq!(heard.worn.lock().unwrap().as_slice(), [(me.to_string(), "avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd".to_string())]);
}

/// Batch 1203 ("the fast walk button got stuck on"): one press of Fast walk's tile is one change, however many times it was counted
/// (a press counted twice turned it back at once); the tile shows what its press flips; a later press is a press again.
#[test]
fn fast_walk_s_tile_changes_once_per_press_and_shows_what_it_flips() {
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    let walk_patches = |heard: &Heard| heard.patches.lock().unwrap().iter().filter_map(|p| p.pointer("/walk_boost/enabled").and_then(serde_json::Value::as_bool)).collect::<Vec<_>>();
    heard.patches.lock().unwrap().clear();
    let snap = person.snap.clone();
    assert!(!snap.settings.walk_boost.enabled, "off on a fresh install");
    person.panels.act(Action::FastWalk, &snap, &mut super::Pressed::default());
    person.panels.act(Action::FastWalk, &snap, &mut super::Pressed::default());
    assert_eq!(walk_patches(&heard), [true], "counted twice: on once, not on and back off");
    let facts = person.panels.facts_of(&snap);
    assert!(facts.fast_walk, "the tile shows what was pressed, before the setting comes back");
    // The setting comes back on; a deliberate press later turns it off.
    let mut on = (*snap).clone();
    on.settings.walk_boost.enabled = true;
    let on = Arc::new(on);
    person.panels.fast_walk_pressed = person.panels.fast_walk_pressed.and_then(|t| t.checked_sub(super::FAST_WALK_AGAIN));
    person.panels.act(Action::FastWalk, &on, &mut super::Pressed::default());
    assert_eq!(walk_patches(&heard), [true, false]);
}

/// Batch 1206, Enzo on the desktop: "when clicking on the back button, a lot of time it just closes the page and doesn't go back to the previous one.
/// Example: All tools -> resources -> back -> [menu disappears]. And it does that with a bunch of other paths." Every screen of the sheet, reached
/// from every other by whatever opens it (a tab, a side tile, a card or chip on a page, a link), on the desktop and in a headset: Back shows the screen it
/// came from, at the scroll it was left at; Back again the one before; and only with none before does the page close. The way back used to count only a
/// list of openers: the Resources and Servers chips, the FPS booster and Translation left nothing to come back to.
#[test]
fn back_returns_to_the_screen_each_route_came_from() {
    // (name, what opens it, its sheet, whether its scroll is the sheet's own)
    let screens: &[(&str, Action, Sheet, bool)] = &[
        ("All tools", Action::All, Sheet::All, false),
        ("Media", Action::Pictures, Sheet::Pictures, false),
        ("Instances", Action::Page(Target::Instances), Sheet::Instances, false),
        ("YouTube", Action::Page(Target::YouTube), Sheet::Menu, false),
        ("Avatar state", Action::Page(Target::States), Sheet::Menu, false),
        ("VR settings", Action::Page(Target::Tracking), Sheet::Tracking, false),
        ("Settings", Action::Settings, Sheet::Settings, true),
        ("FPS booster", Action::Booster, Sheet::Booster, false),
        ("Closing effect", Action::Closing, Sheet::Closing, false),
        ("Translation", Action::Translate, Sheet::Translate, false),
        ("YouTube's history", Action::VideoHistory, Sheet::VideoHistory, false),
        ("Avatar gun", Action::AvatarGun, Sheet::AvatarGun, false),
        ("Public Avatars", Action::PublicAvatars, Sheet::PublicAvatars, false),
        ("Social", Action::Social, Sheet::Social, false),
        ("VRChat servers (chip)", Action::ServiceStatus, Sheet::ServiceStatus, false),
        ("Resources (chip)", Action::Footprint, Sheet::Footprint, false),
        ("Worlds in 3D", Action::Worlds, Sheet::Worlds, false),
    ];
    let go = |person: &mut Person, action: Action| {
        let snap = person.snap.clone();
        person.panels.act(action, &snap, &mut super::Pressed::default());
        person.turn();
    };
    let shown = |person: &Person| (person.panels.facts.sheet, person.panels.facts.sheet_title.clone());
    let mut broken = Vec::new();
    for desktop in [true, false] {
        let mut person = Person::new();
        {
            let snap = Arc::make_mut(&mut person.snap);
            snap.n4n0.desktop_mode = desktop;
            snap.steamvr.running = !desktop;
        }
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        for (from_name, from, from_sheet, scrolls) in screens {
            for (to_name, to, to_sheet, _) in screens.iter().filter(|s| s.0 != *from_name) {
                go(&mut person, *from);
                assert_eq!(person.panels.facts.sheet, Some(*from_sheet), "{from_name} opens");
                let left = shown(&person);
                if *scrolls {
                    (person.panels.facts.gallery_scroll, person.panels.gallery_to) = (37.0, 37.0);
                }
                go(&mut person, *to);
                assert_eq!(person.panels.facts.sheet, Some(*to_sheet), "{from_name} -> {to_name} opens it");
                // Its scroll read before a turn: the bench's short page would bring it back within what it allows (as in a_screen_is_as_it_was_left).
                let snap = person.snap.clone();
                person.panels.act(Action::Back, &snap, &mut super::Pressed::default());
                let scroll = person.panels.gallery_to;
                person.turn();
                let back = shown(&person);
                let route = format!("{} {from_name} -> {to_name} -> Back", if desktop { "desktop" } else { "headset" });
                if back != left {
                    broken.push(format!("{route}: {:?} \"{}\", not {:?} \"{}\"", back.0, back.1, left.0, left.1));
                } else if *scrolls && scroll != 37.0 {
                    broken.push(format!("{route}: at {scroll} rather than where it was left"));
                }
                go(&mut person, Action::Back);
                if person.panels.facts.sheet.is_some() {
                    broken.push(format!("{route} -> Back: {:?} still up, with nothing before {from_name}", shown(&person)));
                    go(&mut person, Action::CloseSheet);
                }
            }
        }
        // Three deep, and back out one by one, through a chip, a card and a link on the page.
        let chain = [Action::All, Action::Footprint, Action::Settings, Action::Booster, Action::Page(Target::Instances), Action::ServiceStatus];
        let mut seen = Vec::new();
        for step in chain {
            go(&mut person, step);
            seen.push(shown(&person));
        }
        for expected in seen.iter().rev().skip(1) {
            go(&mut person, Action::Back);
            assert_eq!(&shown(&person), expected, "desktop {desktop}: back along {chain:?}");
        }
        go(&mut person, Action::Back);
        assert_eq!(person.panels.facts.sheet, None, "desktop {desktop}: the first screen's Back closes the page");
    }
    assert!(broken.is_empty(), "{} routes do not come back:\n{}", broken.len(), broken.join("\n"));
}

/// Batch 1206: a picture chosen for Social's message, or Back from choosing one, is Social again as it was, and the Pictures tab then is the gallery
/// (choosing had stayed on: a picture pressed there went on the message).
#[test]
fn choosing_a_picture_for_social_is_no_step_of_the_way_back() {
    let mut person = Person::new();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    let go = |person: &mut Person, action: Action| {
        let snap = person.snap.clone();
        person.panels.act(action, &snap, &mut super::Pressed::default());
        person.turn();
    };
    go(&mut person, Action::All);
    go(&mut person, Action::Social);
    person.panels.social_picking = true;
    let snap = person.snap.clone();
    person.panels.open_sheet(Sheet::Pictures, orbiters_i18n::mark("Choose a picture to send"), &snap);
    person.panels.trail.push(Action::SocialOpen(person.panels.social.open));
    go(&mut person, Action::Back);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Social));
    assert!(!person.panels.social_picking, "choosing ends with the picker");
    go(&mut person, Action::Back);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "and Social's Back is All tools");
}

/// Batch 1206 (Enzo, on the desktop: "it would be nice to be able to see it in all the other menus"): the status and usage pills float over every page's
/// top right, in a headset at every page size from 60 to 130 % beside either hand's side tiles or the strip, and around VRChat's window at every size it
/// offers in windows from 720p to 4K: above the page's head (never on its tab row), inside its width, on no side tile, caption or strip, and inside VRChat's
/// window on a screen.
#[test]
fn the_status_pills_float_over_every_page_clear_of_the_tabs_and_side_tiles() {
    use orbiters_core::settings::OrbitSettings;
    use super::panels::{Corner, Facts};
    let mut failures = Vec::new();
    let sheets = [Sheet::All, Sheet::Pictures, Sheet::Instances, Sheet::Settings, Sheet::Social, Sheet::Footprint, Sheet::Worlds, Sheet::Menu];
    let beside = |z: Zone| Zone::WING.contains(&z) || matches!(z, Zone::QmCaption | Zone::QmStrip | Zone::QmStop | Zone::QmShare | Zone::WingName);
    let check = |failures: &mut Vec<String>, what: String, corner: egui::Rect, back: egui::Rect, parts: &[Placed]| {
        if corner.bottom() > back.top() + 0.01 || corner.left() < back.left() - 0.01 || corner.right() > back.right() + 0.01 {
            failures.push(format!("{what}: {corner:?} not over the head {back:?}"));
        }
        for part in parts.iter().filter(|p| beside(p.zone)) {
            if part.rect.intersects(corner) {
                failures.push(format!("{what}: on {:?} at {:?}", part.zone, part.rect));
            }
        }
    };
    for sheet in sheets {
        for cpu in [None, Some(7.0)] {
            // In a headset.
            let facts = Facts { desktop: false, sheet: Some(sheet), sheet_title: "Media".into(), corner: Corner { cpu_percent: cpu, gpu_percent: cpu, ..Default::default() }, ..Facts::default() };
            for size in OrbitSettings::PAGE_SIZES_VR {
                let back = super::vr::sheet_place_at(Zone::SheetBack, size);
                let corner = super::corner_placed(&facts, back).expect("floats on every page");
                let (back, corner) = (super::vr::clear_of_sheet_at(back, true, size), super::vr::clear_of_sheet_at(corner, true, size));
                for (layout, places) in [("right hand", super::vr::quick_menu_places(0)), ("left hand", super::vr::quick_menu_places(1)), ("strip", super::vr::strip_places())] {
                    let laid: Vec<Placed> = places.into_iter().map(|p| super::vr::clear_of_sheet_at(p, true, size)).collect();
                    check(&mut failures, format!("headset {sheet:?} {size} {layout} usage {cpu:?}"), corner.rect, back.rect, &laid);
                }
            }
            // Around VRChat's window.
            let facts = Facts { desktop: true, ..facts };
            for client in [egui::vec2(1280.0, 720.0), egui::vec2(1920.0, 1080.0), egui::vec2(2560.0, 1440.0), egui::vec2(3840.0, 2160.0)] {
                for size in OrbitSettings::PAGE_SIZES_DESKTOP {
                    let (_, Some(back)) = zones::sheet_places(client, size) else { failures.push(format!("desktop {client:?} {size}: no page")); continue };
                    let corner = super::corner_placed(&facts, back).expect("floats on every page");
                    if !egui::Rect::from_min_size(egui::pos2(0.0, 0.0), client).contains_rect(corner.rect) {
                        failures.push(format!("desktop {sheet:?} {client:?} {size}: {:?} out of VRChat's window", corner.rect));
                    }
                    for strip in [false, true] {
                        let laid = zones::layout_as(Around::QuickMenu, client, strip);
                        check(&mut failures, format!("desktop {sheet:?} {client:?} {size} strip {strip} usage {cpu:?}"), corner.rect, back.rect, &laid);
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} misplaced:\n{}", failures.len(), failures.join("\n"));
}

/// Batch 1206: a test's menus read no music of this computer and none another test stands in. On the process's watcher, All tools' timeline showed what
/// the machine played, its place moving between two pictures of one test (a_size_change_paints_every_control_of_the_page failed in every full run, and
/// alone whenever something played).
#[test]
fn a_test_s_menus_hear_nothing_of_this_computer() {
    let person = Person::new();
    assert!(!Arc::ptr_eq(&person.panels.media, crate::media::watcher()), "a watcher of its own");
    let other = Panels::new(Arc::new(crate::screenshot::Still), 2.0, false);
    assert!(!Arc::ptr_eq(&person.panels.media, &other.media), "and one no other test stands in on");
    assert!(person.panels.media.reading().1.media.is_none(), "nothing plays");
}

/// Verification of b1208, W2, on a sheet's list (Instances' here; YouTube's results and every sheet's have the same code, `overlay/list_scroll.rs`): one event of
/// many notches from rows away takes it all the way to its end, gliding, and only there a little past it and back; down too. A throw given at once stopped short.
#[test]
fn many_notches_at_once_take_a_sheets_list_to_its_end() {
    use orbiters_n4n0_core::menu::InstanceRow;
    let world = |i: usize| format!("wrld_00000000-0000-4000-8000-{i:012}");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut person = Person::new();
    person.on_a_clock();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::Instances));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Instances));
    let rows: Vec<InstanceRow> = (0..60).map(|i| InstanceRow { location: format!("{}:1234{i}~region(eu)", world(i)), world: format!("World {i}"), at: now - i as u64 * 3600 }).collect();
    person.panels.stage.host.menu.set_instances(rows, true, "");
    person.turns(2);
    let max = super::panels::max_scroll(Sheet::Instances, &person.panels.facts);
    assert!(max > 1500.0, "{max}");
    // Some rows down, at rest.
    person.panels.wheel(-6.0);
    person.turns(240);
    let from = person.panels.facts.gallery_scroll;
    assert!(from > 500.0 && from < max - 500.0 && person.panels.throw == 0.0, "{from} of {max}");
    for (notches, end) in [(40.0, 0.0), (-80.0, max)] {
        person.panels.wheel(notches);
        let (mut past, mut there) = (0.0f32, None);
        for n in 0..300 {
            person.turn();
            let x = person.panels.facts.gallery_scroll;
            past = past.max(-x).max(x - max);
            if there.is_none() && (x - end).abs() < 0.5 {
                there = Some(n);
                assert_eq!(past, 0.0, "{notches} notches: past its end before it got there");
            }
        }
        assert!(there.is_some_and(|n| n < 125), "{notches} notches: at {end} within a second ({there:?}, at {})", person.panels.facts.gallery_scroll);
        assert!(past > 3.0 && past < 40.0, "{notches} notches: a little past ({past})");
        assert_eq!((person.panels.facts.gallery_scroll, person.panels.throw), (end, 0.0), "{notches} notches: back, at rest");
    }
    // A wheel during a throw, against it, either way: the throw gives way (it went on and took the wheel's place as its own).
    for (throw, notches, end) in [(2500.0, 40.0, 0.0), (-2500.0, -80.0, max)] {
        let mid = (max / 2.0).round();
        (person.panels.facts.gallery_scroll, person.panels.gallery_to, person.panels.throw) = (mid, mid, throw);
        person.turn();
        assert!((person.panels.facts.gallery_scroll - mid).abs() > 5.0 && person.panels.throw != 0.0, "thrown");
        person.panels.wheel(notches);
        for _ in 0..300 {
            person.turn();
        }
        assert_eq!((person.panels.facts.gallery_scroll, person.panels.throw), (end, 0.0), "thrown at {throw}, {notches} notches against it");
    }
}

#[cfg(windows)]
#[test]
fn the_video_lease_requires_this_sessions_painted_recording_indicator() {
    use crate::state::VideoRecState;
    let mut person = Person::new();
    person.around = Some(Around::Camera);
    person.turns(3);
    let status = &mut Arc::make_mut(&mut person.snap).video_rec;
    status.session = 778;
    status.state = VideoRecState::Starting;
    status.mic = true;
    person.panels.video_visibility(&person.snap, false, true);
    assert!(person.panels.video_last_shown.is_none(), "the tile still shows Idle");
    person.turns(3);
    person.panels.video_visibility(&person.snap, false, true);
    assert_eq!(person.panels.video_last_shown.map(|b| b.0), Some(778));
    Arc::make_mut(&mut person.snap).video_rec.session = 779;
    person.panels.video_visibility(&person.snap, false, true);
    assert!(person.panels.video_last_shown.is_none(), "a previous session's Stop tile cannot start this one");
}

#[test]
fn the_avatar_state_sheet_empty_save_and_keep_pose_switch_stay_in_sync() {
    use orbiters_n4n0::status::{LocomotionView, StatesView};
    let (mut person, heard) = Person::heard();
    {
        let snap = Arc::make_mut(&mut person.snap);
        snap.settings.n4n0.set_keep_pose(false);
        snap.n4n0.states = StatesView {
            avatar_id: Some("avtr_x".into()),
            avatar_name: Some("FoxGirl".into()),
            states: vec![],
            note: None,
            saving: false,
            avatars: vec![],
            locomotion: Some(LocomotionView {
                system_id: "gogoloco_1_8_6".into(),
                system_name: "GoGo Loco 1.8.6".into(),
                unwritable: vec![],
                has_float: true,
                secondary_systems: vec![],
            }),
            pose_carry: None,
        };
    }
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns(3);
    person.press(Action::Page(Target::States));
    person.turns(3);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
    assert_eq!(person.panels.stage.host.menu.page, orbiters_n4n0_core::menu::Page::States);
    assert!(!person.panels.facts.keep_pose);
    assert_eq!(person.panels.facts.states_locomotion, Some(("This avatar can keep its pose (GoGo Loco)".into(), true)));

    let part = person.panels.list.len();
    let keep_pose_at = (part, super::panels::states_sheet::KEEP_POSE_RECT.center());
    person.panels.hover(Some(keep_pose_at));
    person.turn();
    assert_eq!(person.panels.facts.pointed, Some(Action::KeepPoseToggle));
    heard.patches.lock().unwrap().clear();
    assert!(person.panels.press(&person.snap).clicked);
    person.panels.release();
    person.turns(2);
    assert!(person.panels.facts.keep_pose, "toggle updates immediately");
    let patches = heard.patches.lock().unwrap().clone();
    assert!(
        patches.iter().any(|p| p.pointer("/n4n0/carry_pose") == Some(&serde_json::Value::Bool(true))),
        "toggle patches n4n0.carry_pose: {patches:?}"
    );

    // Syncing back from Settings (another surface turning the setting off) reflects on the overlay sheet.
    Arc::make_mut(&mut person.snap).settings.n4n0.set_keep_pose(true);
    person.turns(2);
    Arc::make_mut(&mut person.snap).settings.n4n0.set_keep_pose(false);
    person.turns(2);
    assert!(!person.panels.facts.keep_pose, "external setting change syncs to the overlay");

    // Empty-state Save current state button right inside the card opens Page::NewState.
    let save_at = (part, egui::pos2(512.0, 386.0));
    person.panels.hover(Some(save_at));
    person.turn();
    assert!(person.panels.press(&person.snap).clicked);
    person.panels.release();
    person.turns(2);
    assert_eq!(person.panels.stage.host.menu.page, orbiters_n4n0_core::menu::Page::NewState);
}


/// The states a person leaves the menus in without touching them (batch 1212): nothing up, VRChat's Quick Menu with our side tiles, the wheel, and a page open
/// beside the side tiles (All tools, Photos & captures, N4N0's YouTube page).
const LEFT_AT_REST: [(&str, Option<Around>, Option<Action>); 6] = [
    ("nothing up", None, None),
    ("the Quick Menu's side tiles", Some(Around::QuickMenu), None),
    ("the wheel", Some(Around::Wheel), None),
    ("All tools beside the side tiles", Some(Around::QuickMenu), Some(Action::All)),
    ("Photos & captures beside the side tiles", Some(Around::QuickMenu), Some(Action::Pictures)),
    ("YouTube beside the side tiles", Some(Around::QuickMenu), Some(Action::Page(Target::YouTube))),
];

/// Batch 1212 (an idle panel costs the headset nothing): with every part up at rest, turn after turn of the overlay's loop (the panels' own turn, as `vr.rs`
/// takes it, the page worker's way and the processor's) runs no egui pass and hands SteamVR no picture, while the service publishes its state anew each turn
/// (a fresh snapshot whose menus' facts did not change, as VRChat's wrists and OSC move it many times a second). Each picture handed over is
/// `SetOverlayTexture` for the compositor and a copy and a flush on our device: at the headset's rate, for nothing seen to change, that is what must never
/// come back.
#[test]
fn an_idle_menu_draws_nothing_and_hands_steamvr_nothing() {
    for worker in [false, true] {
        for (name, around, page) in LEFT_AT_REST {
            left_at_rest_draws_nothing(name, around, page, worker, false);
        }
    }
}

/// Batch 1213: Best look at rest costs what Optimized does, nothing a turn. Its opening is over, its last frame is a still like any other, and the frosted glass
/// under All tools and under a page's head is a small picture laid once: turn after turn at rest, no egui pass and nothing handed to SteamVR. (On this thread: a
/// test's look and picture are its own thread's, so the page worker's way is the test above.)
///
/// Review of nightly.64, R9: Best look is the person's setting, in each case's own settings, and it is checked to be on in every turn counted. It was
/// set once beside settings that said Optimized, and the first turn took Optimized from them: this test measured Optimized.
#[test]
fn best_look_at_rest_draws_nothing() {
    let (w, h) = (1408usize, 891usize);
    let picture = egui::ColorImage::new([w, h], (0..w * h).map(|i| egui::Color32::from_rgb((i % w % 251) as u8, (i / w % 241) as u8, 40)).collect());
    super::ground::with_picture(picture, || {
        for (name, around, page) in LEFT_AT_REST {
            left_at_rest_draws_nothing(name, around, page, false, true);
        }
    });
    super::ground::set_best(false);
}

/// Batch 1213 (the overlay's memory): with its pages painted on its own loop (the desktop's way), the page worker's thread and its page-sized canvas are
/// never made, whatever is opened; with the worker, the first page asks for them.
#[test]
fn pages_painted_on_the_loop_never_start_the_page_worker() {
    for worker in [false, true] {
        let mut person = Person::with_a_song();
        person.panels.stage.async_pages = worker;
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        // Settings is a tile of All tools.
        for page in [Action::All, Action::Pictures, Action::All, Action::Settings] {
            person.press(page);
            person.turns(6);
        }
        assert_eq!(person.panels.stage.painter.started(), worker, "worker {worker}");
    }
}

fn left_at_rest_draws_nothing(name: &str, around: Option<Around>, page: Option<Action>, worker: bool, best: bool) {
    const IDLE_TURNS: usize = 300;
    let mut person = Person::new();
    if best {
        let mut settings = Settings::default();
        settings.orbit.rendering = orbiters_core::settings::MenuRendering::BestLook;
        person.snap = Arc::new(crate::screenshot::idle_snapshot(&settings, &[]));
    }
    person.panels.stage.async_pages = worker;
    person.around = around;
    person.turns(3);
    if let Some(page) = page {
        person.press(page);
    }
    // A first reading of what Orbiters uses (the pill over a sheet comes with it), in before counting starts.
    let mut published = (*person.snap).clone();
    published.n4n0.resources = usage(0);
    person.snap = Arc::new(published);
    person.turns_until_at_rest(name);
    // What arrives late (the gallery's pictures, a worker's last part) is in before counting starts.
    let began = Instant::now();
    // The pictures too (batch 1235, 2026-12-24): they were not waited for, and on a starved computer one came among the turns counted.
    while person.panels.stage.painter.busy() || person.panels.recents.pictures_awaited() > 0 {
        let awaited = person.panels.recents.pictures_awaited();
        assert!(began.elapsed() < AT_REST_HANG, "{name}: the page worker never went idle, or {awaited} pictures never came");
        std::thread::sleep(Duration::from_millis(2));
        person.turn();
    }
    person.turns(20);
    person.panels.drawn.take();
    super::WAKES.with(|w| w.borrow_mut().clear());
    let mut handed: Vec<Zone> = Vec::new();
    for i in 0..IDLE_TURNS {
        let mut published = (*person.snap).clone();
        published.vrchat_wrists_ns = [i as u64 + 1; 2];
        published.vrchat_world_moved_ns = i as u64 + 1;
        // What Orbiters uses, read about every second and never quite the same, though the pill over a sheet says the
        // same whole percents (b1212: with the side tiles up, every reading painted every part again, to the same pixels).
        published.n4n0.resources = usage(i);
        person.snap = Arc::new(published);
        std::thread::sleep(Duration::from_micros(200));
        handed.extend(turn_sized(&mut person.panels, &person.snap, person.around, person.library, 0.011, 1.0).into_iter().map(|(zone, _, _)| zone));
        assert_eq!(super::ground::best(), best, "{name}: Best look {best} at turn {i}");
    }
    let passes = person.panels.drawn.take();
    let wakes = super::WAKES.with(|w| w.borrow().iter().take(40).cloned().collect::<Vec<_>>().join("\n  "));
    assert_eq!((passes, handed.as_slice()), (0, &[][..]), "{name} (page worker {worker}): {IDLE_TURNS} turns at rest drew {passes} egui passes and handed SteamVR {handed:?}; what woke it:\n  {wakes}");
    assert!(!person.panels.animating(), "{name}: nothing moves, so the loop is not paced as if it did");
}

/// A picture asked for is awaited from the moment it is asked to the turn that takes it in, a failed one too: what a test at rest waits for.
#[test]
fn a_picture_is_awaited_until_a_turn_takes_it_in() {
    use super::recents::{begin_next, PicturesAsked};
    use orbiters_core::locks::*;
    let mut person = Person::new();
    let recents = &mut person.panels.recents;
    assert_eq!(recents.pictures_awaited(), 0, "nothing asked");
    let asked: PicturesAsked = Default::default();
    let (give, got) = std::sync::mpsc::sync_channel(4);
    recents.reader = Some((asked.clone(), got));
    asked.0.locked().extend(["one", "two"].map(|p| crate::worlds::Picture::Session(p.into())));
    assert_eq!(recents.pictures_awaited(), 2, "asked");
    let picture = begin_next(&mut asked.0.locked(), &asked.2).unwrap();
    assert_eq!(recents.pictures_awaited(), 2, "one being read");
    give.send((picture, None)).unwrap();
    assert_eq!(recents.pictures_awaited(), 2, "read, and no turn has taken it in");
    recents.pictures_came();
    assert_eq!(recents.pictures_awaited(), 1, "the other one is left");
}

/// What Orbiters uses, at reading `i`: never quite the same, though the usage pill over a sheet says the same whole percents.
fn usage(i: usize) -> orbiters_core::slice::Slice<Vec<orbiters_n4n0::status::ProcessUsage>> {
    orbiters_core::slice::Slice::new(vec![orbiters_n4n0::status::ProcessUsage {
        name: "Orbiters - N4N0".into(),
        cpu_percent: (3.0 + (i % 7) as f32 * 0.05) * crate::perf::cores(),
        memory_mb: 180.0 + i as f32,
        gpu_percent: Some(0.6 + (i % 5) as f32 * 0.05),
        ..Default::default()
    }])
}

/// Batch 1212, the other half: what a person sees change reaches the headset at once. A laser coming onto a side tile lights it in the next turn's picture
/// (processor's way), or in the turn the page worker hands its picture back, with no turn between (worker's way); each part it changed drawn, and those parts alone.
#[test]
fn a_visible_change_reaches_steamvr_on_the_next_turn() {
    for worker in [false, true] {
        let mut person = Person::new();
        person.panels.stage.async_pages = worker;
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.turns_until_at_rest("the side tiles");
        let began = Instant::now();
        while person.panels.stage.painter.busy() {
            assert!(began.elapsed() < AT_REST_HANG, "the page worker never went idle");
            std::thread::sleep(Duration::from_millis(2));
            person.turn();
        }
        person.turns(5);
        person.panels.drawn.take();
        let (part, at) = person.find(Action::Pictures).expect("the side tiles' Photos & captures");
        let zone = person.panels.all().nth(part).map(|p| p.zone).unwrap();
        person.panels.hover(Some((part, at)));
        let mut turns = 0;
        let mut handed = Vec::new();
        let handed = loop {
            handed.extend(turn_sized(&mut person.panels, &person.snap, person.around, person.library, 0.011, 1.0));
            turns += 1;
            if handed.iter().any(|(z, _, _)| *z == zone) {
                break handed;
            }
            assert!(worker, "the processor's way: in the very next turn");
            // The worker's way: only while the worker paints it, never a turn after it is done.
            let began = Instant::now();
            while person.panels.stage.painter.paint_pending() && began.elapsed() < AT_REST_HANG {
                std::thread::sleep(Duration::from_micros(200));
            }
            assert!(turns <= 2, "the worker had its picture and the next turn did not hand it over ({turns} turns)");
        };
        // The lit tile, and the caption that names what is pointed at: what changed on screen, nothing else.
        let zones: Vec<_> = handed.iter().map(|(z, _, _)| *z).collect();
        assert!(zones.contains(&zone), "page worker {worker}: the lit tile is handed over: {zones:?}");
        assert!(zones.iter().all(|z| *z == zone || *z == Zone::QmCaption), "page worker {worker}: only what changed: {zones:?}");
        for (z, _, changed) in &handed {
            assert!(changed[2] > changed[0] && changed[3] > changed[1], "a part of {z:?} changed: {changed:?}");
        }
        let passes = person.panels.drawn.take();
        assert!(passes >= zones.len() as u64, "page worker {worker}: each handed part was drawn ({passes} passes)");
        // And once lit, nothing more: no pass, no picture.
        let after: usize = (0..50).map(|_| turn_sized(&mut person.panels, &person.snap, person.around, person.library, 0.011, 1.0).len()).sum();
        assert_eq!((after, person.panels.drawn.take()), (0, 0), "page worker {worker}: lit, then at rest");
    }
}

/// Batch 1213 (Enzo: "when having a world selected with 3D capture shown in 'small here' mode and going back to the list of world or elsewhere, the 3D capture
/// appears behind the menu instead of just turning off"): a capture lying small in its world's page goes when that page does, back to the list, to another
/// sheet or with the menu closed; it does not come back by itself. One taken in a hand, or shown around the person, stays; the world's own pages keep it.
#[test]
fn a_small_capture_in_its_world_s_page_goes_with_the_page() {
    use crate::overlay::worlds::{panel::{Action as ViewAction, Status}, Relayed};
    let hides = |asked: &[Relayed]| asked.iter().filter(|a| matches!(a, Relayed::View(ViewAction::Hide))).count();
    let found = orbiters_core::maps::FoundWorld { world: orbiters_core::maps::World { world_id: "wrld_small_here".into(), name: "Small here".into(), ..Default::default() }, ..Default::default() };
    let entry = crate::overlay::worlds::catalog::Entry::world(&found, None, Default::default());
    let id = entry.id;
    let docked = Status { headset: true, small: true, small_docked: true, shown: true, current: Some(id), ..Default::default() };
    // On its page, small in its hole: shown, then left in each way.
    let on_its_page = || {
        let mut person = Person::new();
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Worlds);
        person.turns(2);
        person.panels.stage.worlds.as_mut().unwrap().pick_for_test(entry.clone());
        person.turn();
        for _ in 0..3 {
            assert_eq!(hides(&person.panels.world_relay(docked.clone())), 0, "small in its world's page, it stays");
            person.turn();
        }
        person
    };
    // After changing cards a stale status from the old hole cannot reclaim
    // ownership or hide the incoming capture. An explicit Around me also wins.
    let mut person = on_its_page();
    let mut next = entry.clone();
    next.id += 1;
    let new_id = next.id;
    person.panels.stage.worlds.as_mut().unwrap().pick_for_test(next.clone());
    let ask = [Relayed::View(ViewAction::Small(true)), Relayed::Show(next)];
    assert!(person.panels.small_here_left(&docked, &ask).is_none());
    assert!(person.panels.small_here_left(&docked, &[]).is_none());
    assert_eq!(person.panels.small_here, Some(new_id));
    let loading = Status { current: Some(new_id), small_docked: false, ..docked.clone() };
    assert!(person.panels.small_here_left(&loading, &[]).is_none());
    assert_eq!(person.panels.small_here, Some(new_id));
    assert!(person.panels.small_here_left(&loading, &[Relayed::View(ViewAction::Small(false))]).is_none());
    assert!(person.panels.small_here.is_none());
    drop(person);
    // Back to the list.
    let mut person = on_its_page();
    assert!(person.panels.stage.worlds.as_mut().unwrap().back_within(), "back to the list of worlds");
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(docked.clone())), 1, "back to the list: it goes");
    let gone = Status { small: true, current: None, ..docked.clone() };
    for _ in 0..3 {
        assert_eq!(hides(&person.panels.world_relay(gone.clone())), 0, "asked once");
        person.turn();
    }
    // That world opened again: nothing comes back by itself.
    person.panels.stage.worlds.as_mut().unwrap().pick_for_test(entry.clone());
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(gone.clone())), 0);
    // Another sheet.
    drop(person);
    let mut person = on_its_page();
    person.press(Action::Page(Target::Instances));
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(docked.clone())), 1, "another page: it goes");
    // The menu closed.
    drop(person);
    let mut person = on_its_page();
    person.around = None;
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(docked.clone())), 1, "the menu closed: it goes");
    // Its world's own page (its comments): still its world.
    drop(person);
    let mut person = on_its_page();
    person.panels.stage.worlds.as_mut().unwrap().panel.page = crate::overlay::worlds::panel::Page::Comments;
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(docked.clone())), 0, "its world's comments: it stays");
    // Taken in a hand, then the page left: it is the person's, it stays.
    drop(person);
    let mut person = on_its_page();
    let taken = Status { small_taken: true, ..docked.clone() };
    let _ = person.panels.world_relay(taken.clone());
    person.around = None;
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(taken)), 0, "in a hand it stays");
    // Shown around the person from its page: it stays as they look around.
    drop(person);
    let mut person = on_its_page();
    let around = Status { small: false, small_docked: false, ..docked.clone() };
    let _ = person.panels.world_relay(around.clone());
    person.around = None;
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(around)), 0, "around the person it stays");
}

/// CT4 (review of the camera and overlay tools, batch 1214): Small here pressed on a world not downloaded yet belongs to its page from the press, not only once it
/// lies docked: Back to the list while it downloads cancels it (no small view standing behind the menu when the download ends). A capture that replaced it, or
/// one taken in a hand, is left alone.
#[test]
fn small_here_asked_then_left_while_it_downloads_does_not_show_behind_the_menu() {
    use crate::overlay::worlds::{panel::{Action as ViewAction, Status}, Relayed};
    let hides = |asked: &[Relayed]| asked.iter().filter(|a| matches!(a, Relayed::View(ViewAction::Hide))).count();
    let found = orbiters_core::maps::FoundWorld { world: orbiters_core::maps::World { world_id: "wrld_small_late".into(), name: "Small late".into(), ..Default::default() }, ..Default::default() };
    let entry = crate::overlay::worlds::catalog::Entry::world(&found, None, Default::default());
    let id = entry.id;
    // Nothing shown before; then downloading, small asked, nothing docked or shown yet.
    let before = Status { headset: true, ..Default::default() };
    let downloading = Status { headset: true, small: true, current: Some(id), download: Some(orbiters_core::transfer::Reading { done: 3_000_000, total: Some(10_000_000), shows: true, ..Default::default() }), ..Default::default() };
    let asked_on_its_page = || {
        let mut person = Person::new();
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Worlds);
        person.turns(2);
        person.panels.stage.worlds.as_mut().unwrap().pick_for_test(entry.clone());
        person.turn();
        // Small here pressed: what the page relays to the view.
        person.panels.local_asked.extend([Relayed::View(ViewAction::Small(true)), Relayed::Show(entry.clone())]);
        let asked = person.panels.world_relay(before.clone());
        assert_eq!(hides(&asked), 0, "not hidden on a status from before the request");
        person.turn();
        for _ in 0..3 {
            assert_eq!(hides(&person.panels.world_relay(downloading.clone())), 0, "downloading on its page, it stays");
            person.turn();
        }
        person
    };
    // Back to the list during the download: cancelled.
    let mut person = asked_on_its_page();
    assert!(person.panels.stage.worlds.as_mut().unwrap().back_within(), "back to the list of worlds");
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(downloading.clone())), 1, "left while it downloads: it goes");
    // The download ends late, the view shows it free-standing for a turn before the hide reaches it: asked once, not again.
    let gone = Status { current: None, ..downloading.clone() };
    assert_eq!(hides(&person.panels.world_relay(gone)), 0, "asked once");
    // Another capture replaced it before the page was left: that one is not hidden.
    drop(person);
    let mut person = asked_on_its_page();
    let successor = Status { current: Some(id.wrapping_add(1)), ..downloading.clone() };
    let _ = person.panels.world_relay(successor.clone());
    assert!(person.panels.stage.worlds.as_mut().unwrap().back_within());
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(successor)), 0, "a successor stays");
    // Taken in a hand as soon as it showed, then the page left: the person's, it stays.
    drop(person);
    let mut person = asked_on_its_page();
    let taken = Status { small_taken: true, shown: true, download: None, ..downloading.clone() };
    let _ = person.panels.world_relay(taken.clone());
    person.around = None;
    person.turn();
    assert_eq!(hides(&person.panels.world_relay(taken)), 0, "in a hand it stays");
}

/// Batch 1213 item 2 (Enzo: "Make the 'Hide tiles' of the radial wheel separated to the 'Hide tiles' of the quick menu"): the wheel's ring and the Quick Menu's
/// tiles are hidden each on its own, each saved on its own (`orbit.hidden_wheel`, `orbit.hidden`), across openings and a restart. Hidden, the wheel shows only its
/// Show, bent along the top of VRChat's wheel.
#[test]
fn the_wheel_and_the_quick_menu_hide_each_on_their_own() {
    let hide = |person: &mut Person| {
        let snap = person.snap.clone();
        person.panels.act(Action::Hide, &snap, &mut super::Pressed::default());
        person.turns(2);
    };
    let shown = |person: &Person| person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect::<Vec<Zone>>();
    let (mut person, heard) = Person::heard();
    // Hidden around the wheel.
    person.around = Some(Around::Wheel);
    person.turns(3);
    assert!(shown(&person).contains(&Zone::WheelWorlds), "the ring shows");
    hide(&mut person);
    assert!(person.panels.hidden(), "the wheel's ring hidden");
    assert_eq!(shown(&person), vec![Zone::WheelHide], "only the wheel's Show");
    let show = person.panels.all().find(|p| p.zone == Zone::WheelHide).unwrap();
    assert!(zones::is_wheel_show(&show.placed), "bent along the top of the wheel, not the head's pill: {:?}", show.placed.rect);
    assert_eq!(heard.patches.lock().unwrap().last(), Some(&serde_json::json!({ "orbit": { "hidden_wheel": true } })), "saved as the wheel's");
    // The Quick Menu's tiles are not.
    person.around = None;
    person.turns(2);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert!(!person.panels.hidden(), "the Quick Menu's tiles are not hidden by the wheel's Hide");
    assert!(shown(&person).contains(&Zone::WingWorlds), "its tiles show");
    // Hidden around the Quick Menu: the wheel's state is its own.
    hide(&mut person);
    assert!(person.panels.hidden());
    assert_eq!(heard.patches.lock().unwrap().last(), Some(&serde_json::json!({ "orbit": { "hidden": true } })), "saved as the Quick Menu's");
    // Shown again around the wheel: the Quick Menu stays hidden.
    person.around = Some(Around::Wheel);
    person.turns(3);
    assert!(person.panels.hidden(), "still hidden around the wheel");
    hide(&mut person);
    assert!(!person.panels.hidden() && shown(&person).contains(&Zone::WheelWorlds), "the ring back");
    assert_eq!(heard.patches.lock().unwrap().last(), Some(&serde_json::json!({ "orbit": { "hidden_wheel": false } })));
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    assert!(person.panels.hidden(), "the Quick Menu's tiles stay hidden");
    assert_eq!(shown(&person), vec![Zone::SheetPeek], "only its own Show pill, where it was");
    // A restart with only the wheel's saved hidden (one person at a time).
    drop(person);
    let mut restarted = Person::new();
    let mut snap = (*restarted.snap).clone();
    snap.settings.orbit = serde_json::from_str(&serde_json::to_string(&orbiters_core::settings::OrbitSettings { hidden_wheel: true, ..Default::default() }).unwrap()).unwrap();
    restarted.snap = Arc::new(snap);
    restarted.around = Some(Around::QuickMenu);
    restarted.turns(3);
    assert!(!restarted.panels.hidden() && shown(&restarted).contains(&Zone::WingWorlds), "the Quick Menu's tiles show after a restart");
    restarted.around = Some(Around::Wheel);
    restarted.turns(3);
    assert!(restarted.panels.hidden(), "the wheel's ring stays hidden after a restart");
    assert_eq!(shown(&restarted), vec![Zone::WheelHide]);
    // Settings saved before the split read as they did for the Quick Menu.
    let old: orbiters_core::settings::OrbitSettings = serde_json::from_str(r#"{"hidden":true}"#).unwrap();
    assert!(old.hidden && !old.hidden_wheel);
}

/// CT7 (review of the camera and overlay tools, batch 1214): All tools asked for (a shortcut, the service's request) while the wheel is up and hidden opens the
/// standalone menu around the Quick Menu. Only that menu's Hide is undone: the wheel's ring stays hidden until the person shows it again, whatever the Quick
/// Menu's own Hide was.
#[test]
fn all_tools_asked_for_over_a_hidden_wheel_leaves_the_wheel_hidden() {
    let hide = |person: &mut Person| {
        let snap = person.snap.clone();
        person.panels.act(Action::Hide, &snap, &mut super::Pressed::default());
        person.turns(2);
    };
    for quick_menu_hidden in [false, true] {
        let (mut person, heard) = Person::heard();
        if quick_menu_hidden {
            person.around = Some(Around::QuickMenu);
            person.turns(3);
            hide(&mut person);
            assert!(person.panels.hidden());
        }
        person.around = Some(Around::Wheel);
        person.turns(3);
        hide(&mut person);
        assert!(person.panels.hidden(), "the wheel's ring hidden");
        heard.patches.lock().unwrap().clear();
        // The standalone menu asked for with the hidden wheel still up: it opens around the Quick Menu, shown.
        person.panels.unhide_for(Some(Around::QuickMenu));
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        assert!(!person.panels.hidden(), "the menu asked for shows (Quick Menu hidden before: {quick_menu_hidden})");
        let patches = heard.patches.lock().unwrap().clone();
        assert!(!patches.contains(&serde_json::json!({ "orbit": { "hidden_wheel": false } })), "the wheel's Hide is not saved as off: {patches:?}");
        assert_eq!(patches.contains(&serde_json::json!({ "orbit": { "hidden": false } })), quick_menu_hidden, "only the Quick Menu's own Hide undone: {patches:?}");
        // The next wheel: still hidden, only its Show.
        person.around = None;
        person.turns(2);
        person.around = Some(Around::Wheel);
        person.turns(3);
        assert!(person.panels.hidden(), "the wheel's ring stays hidden (Quick Menu hidden before: {quick_menu_hidden})");
        assert_eq!(person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect::<Vec<Zone>>(), vec![Zone::WheelHide]);
    }
}

/// The VR sandbox's `type <words>` (its press inlet) searches on N4N0's YouTube page and leaves YouTube's results up, where Drop in world is pressed next;
/// with no page of the menu up it asks nothing. (Pressed as panel actions, each letter opened a page and left All tools up: sandbox session 2, 2026-12-12.)
#[test]
fn the_sandbox_s_typed_search_shows_youtube_s_results() {
    let (mut person, _heard) = Person::heard();
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::All);
    person.turns(2);
    let snap = person.snap.clone();
    assert!(!person.panels.sandbox_search("lofi", &snap), "All tools has no search");
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Menu));
    assert!(person.panels.sandbox_search("lofi", &snap));
    person.turns(2);
    assert_eq!(person.panels.facts.sheet, Some(Sheet::Results), "YouTube's results, not All tools");
    assert_eq!(person.panels.stage.host.menu.results_for, "lofi");
}

/// Batch 1213 item 1 (Enzo: "I clicked the 'drop in world' button while wearing the sample n4n0 demo avatar and nothing happened"): YouTube's results' Drop in
/// world drops in one press, with nothing copied before (N4N0's menu dropped only the row copied first: the press did nothing at all), and what comes of every
/// Drop is said in the caption: the card out, out with VRChat sending nothing, none coming out, Orbiters' OSC off, or no N4N0 on the avatar worn.
#[test]
fn drop_in_world_drops_at_once_and_never_says_nothing() {
    use crate::ipc::N4n0Command;
    use orbiters_i18n::tr;
    use orbiters_n4n0_core::menu::Page;
    let on_results = |can_drop: bool, osc: bool| {
        let (mut person, heard) = Person::heard();
        let mut snap = (*person.snap).clone();
        snap.n4n0.can_drop = can_drop;
        snap.n4n0.avatar_id = Some("avtr_demo".into());
        snap.n4n0.avatar_read = true;
        snap.n4n0.prop_sync = can_drop.then_some(1);
        snap.osc = crate::state::OscStatus { enabled: osc, receiving: true, heard_lately: true, ..Default::default() }.into();
        snap.vrchat.running = true;
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Page(Target::YouTube));
        person.turns(2);
        person.panels.stage.host.menu.results = crate::overlay::menu_pages::sample_videos();
        person.panels.stage.host.menu.page = Page::Results;
        person.turns(2);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Results));
        assert_eq!(person.panels.stage.host.menu.copied, None, "nothing copied before");
        (person, heard)
    };
    let drops = |heard: &Heard| heard.n4n0.lock().unwrap().iter().filter(|c| matches!(c, N4n0Command::Drop { .. })).count();
    let note = |person: &Person| person.panels.facts.note.clone().map(|(title, _)| title);
    // The avatar's N4N0 can drop: one press, a card asked for; out, said.
    let (mut person, heard) = on_results(true, true);
    person.press(Action::VideoDrop(0));
    assert_eq!(drops(&heard), 1, "dropped at the first press: {:?}", heard.said());
    let link = person.panels.drop_sent.as_ref().map(|d| d.link.clone()).expect("its outcome is followed");
    let mut snap = (*person.snap).clone();
    snap.n4n0.card = Some(orbiters_n4n0::status::CardView { title: "t".into(), link: link.clone(), left: 30, serial: 1, out_sent: true });
    person.snap = Arc::new(snap);
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("Dropped in the world")));
    // Out, but VRChat sends nothing (its OSC off): said, with how to turn it on.
    drop(person);
    let (mut person, _heard) = on_results(true, true);
    person.press(Action::VideoDrop(1));
    let link = person.panels.drop_sent.as_ref().map(|d| d.link.clone()).unwrap();
    let mut snap = (*person.snap).clone();
    snap.n4n0.card = Some(orbiters_n4n0::status::CardView { title: "t".into(), link, left: 30, serial: 1, out_sent: true });
    snap.osc = crate::state::OscStatus { enabled: true, receiving: false, ..Default::default() }.into();
    person.snap = Arc::new(snap);
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("The card is out, but VRChat sends nothing")));
    // None comes out in time: said.
    drop(person);
    let (mut person, _heard) = on_results(true, true);
    person.press(Action::VideoDrop(0));
    if let Some(sent) = person.panels.drop_sent.as_mut() {
        sent.at -= super::DROP_WAIT + Duration::from_millis(100);
    }
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("No card came out")));
    assert!(person.panels.drop_sent.is_none());
    // Orbiters' OSC off: nothing asked, said why.
    drop(person);
    let (mut person, heard) = on_results(true, false);
    person.press(Action::VideoDrop(0));
    assert_eq!(drops(&heard), 0);
    assert_eq!(note(&person).as_deref(), Some(tr("OSC is off in Orbiters")));
    // No N4N0 on the avatar worn: no Drop in world at all; Play on hand player is disabled/greyed and clicking it does nothing
    // (never opens desktop window or Unity projects).
    drop(person);
    let (mut person, heard) = on_results(false, true);
    assert!(person.find(Action::VideoDrop(0)).is_none(), "no Drop without N4N0");
    let pages_before = heard.pages.lock().unwrap().len();
    person.press(Action::VideoPlay(0));
    assert_eq!(drops(&heard), 0);
    assert_eq!(heard.pages.lock().unwrap().len(), pages_before, "disabled Play never opens desktop window or another page");
    assert!(person.panels.hand_asked.is_none(), "disabled Play never starts hand player");
}

/// Regression for batch 1219 Item 6: in VR (`worlds_here = true`), clicking "Play on hand player" must NEVER silently fall back
/// to opening/playing in the desktop window (even when avatar detection hasn't finished yet); once on an N4N0 avatar with hand player,
/// it routes directly to `hand_asked` (playing on the avatar's screen).
#[cfg(windows)]
#[test]
fn play_on_hand_player_in_vr_never_falls_back_to_desktop_window() {
    use orbiters_n4n0_core::menu::Page;
    let (mut person, heard) = Person::heard();
    person.panels.worlds_here = true;
    let mut snap = (*person.snap).clone();
    snap.vrchat.running = true;
    snap.n4n0.avatar_id = None;
    snap.n4n0.avatar_read = false;
    snap.n4n0.player = false;
    person.snap = Arc::new(snap.clone());
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    person.panels.stage.host.menu.results = crate::overlay::menu_pages::sample_videos();
    person.panels.stage.host.menu.page = Page::Results;
    person.panels.open_sheet(Sheet::Results, "Results", &person.snap.clone());
    person.turns(2);

    // 1. Avatar not read yet: Play is greyed, Drop is hidden, clicking Play NEVER opens desktop window!
    assert!(person.panels.facts.player_why.greyed());
    assert!(person.find(Action::VideoDrop(0)).is_none());
    let pages_before = heard.pages.lock().unwrap().len();
    person.press(Action::VideoPlay(0));
    assert_eq!(heard.pages.lock().unwrap().len(), pages_before, "never route VR Play on hand player to desktop window");
    assert!(person.panels.hand_asked.is_none());

    // 2. Switched to N4N0 demo avatar with hand player: Play routes to avatar's hand screen (`hand_asked`), never desktop window!
    snap.n4n0.avatar_id = Some(crate::controller::notice_switch::DEMO_AVATAR_ID.into());
    snap.n4n0.avatar_read = true;
    snap.n4n0.prop_sync = Some(8);
    snap.n4n0.player = true;
    snap.n4n0.can_drop = true;
    person.snap = Arc::new(snap);
    person.turns(2);
    assert!(!person.panels.facts.player_why.greyed());
    assert!(person.find(Action::VideoDrop(0)).is_some());
    person.press(Action::VideoPlay(0));
    assert_eq!(heard.pages.lock().unwrap().len(), pages_before, "still never opens desktop window");
    assert!(person.panels.hand_asked.is_some(), "plays directly on avatar hand screen");
}

/// CT5 (review of the camera and overlay tools, batch 1214): a Drop is answered by its own card only, and says no more than what was seen. A second Drop of
/// the link whose card is still out is not confirmed by that card (even when its command came to nothing); a card not yet sent to VRChat is not "in the
/// world"; VRChat heard from within the last minute but not lately (its OSC turned off a moment ago) is said as VRChat sending nothing; VRChat known to be
/// stopped refuses the Drop at once, asking nothing.
#[test]
fn a_drop_is_answered_by_its_own_card_and_only_as_far_as_it_went() {
    use crate::ipc::N4n0Command;
    use orbiters_i18n::tr;
    use orbiters_n4n0::status::CardView;
    use orbiters_n4n0_core::menu::Page;
    let on_results = |card: Option<CardView>, heard_lately: bool, running: bool| {
        let (mut person, heard) = Person::heard();
        let mut snap = (*person.snap).clone();
        snap.n4n0.can_drop = true;
        snap.n4n0.avatar_id = Some("avtr_demo".into());
        snap.n4n0.avatar_read = true;
        snap.n4n0.prop_sync = Some(1);
        snap.n4n0.card = card;
        snap.osc = crate::state::OscStatus { enabled: true, receiving: true, heard_lately, ..Default::default() }.into();
        snap.vrchat.running = running;
        person.snap = Arc::new(snap);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Page(Target::YouTube));
        person.turns(2);
        person.panels.stage.host.menu.results = crate::overlay::menu_pages::sample_videos();
        person.panels.stage.host.menu.page = Page::Results;
        person.turns(2);
        (person, heard)
    };
    let drops = |heard: &Heard| heard.n4n0.lock().unwrap().iter().filter(|c| matches!(c, N4n0Command::Drop { .. })).count();
    let note = |person: &Person| person.panels.facts.note.clone().map(|(title, _)| title);
    let card = |person: &mut Person, card: Option<CardView>| {
        let mut snap = (*person.snap).clone();
        snap.n4n0.card = card;
        person.snap = Arc::new(snap);
    };
    // The first Drop's card still out, the same link dropped again: that card says nothing of this Drop, whose command may never be taken.
    let (mut probe, _) = on_results(None, true, true);
    probe.press(Action::VideoDrop(0));
    let link = probe.panels.drop_sent.as_ref().map(|d| d.link.clone()).expect("followed");
    drop(probe);
    let first = CardView { title: "t".into(), link: link.clone(), left: 30, serial: 1, out_sent: true };
    let (mut person, heard) = on_results(Some(first.clone()), true, true);
    person.press(Action::VideoDrop(0));
    assert_eq!(drops(&heard), 1);
    person.turns(3);
    assert_eq!(note(&person), None, "the earlier card does not answer this Drop");
    assert!(person.panels.drop_sent.is_some(), "still followed");
    // Refused by the avatar's N4N0 (no new card): none came out, said in time.
    if let Some(sent) = person.panels.drop_sent.as_mut() {
        sent.at -= super::DROP_WAIT + Duration::from_millis(100);
    }
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("No card came out")));
    // Its own card, put out but not yet sent to VRChat: not said; sent: in the world.
    drop(person);
    let (mut person, _) = on_results(Some(first.clone()), true, true);
    person.press(Action::VideoDrop(0));
    card(&mut person, Some(CardView { serial: 2, out_sent: false, ..first.clone() }));
    person.turns(3);
    assert_eq!(note(&person), None, "a card not sent yet is not in the world");
    card(&mut person, Some(CardView { serial: 2, out_sent: true, ..first.clone() }));
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("Dropped in the world")));
    // VRChat heard within the minute, not lately: its OSC may be off, said so rather than "in the world".
    drop(person);
    let (mut person, _) = on_results(None, false, true);
    person.press(Action::VideoDrop(0));
    card(&mut person, Some(CardView { serial: 1, ..first.clone() }));
    person.turns(2);
    assert_eq!(note(&person).as_deref(), Some(tr("The card is out, but VRChat sends nothing")));
    // VRChat stopped: refused at once, nothing asked.
    drop(person);
    let (mut person, heard) = on_results(None, true, false);
    person.press(Action::VideoDrop(0));
    assert_eq!(drops(&heard), 0);
    assert!(person.panels.drop_sent.is_none());
    assert_eq!(person.panels.facts.note.clone().map(|(_, line)| line).as_deref(), Some(tr("VRChat is not running.")));
}

/// CT6 (review of the camera and overlay tools, batch 1214): a Drop pressed on a result a refresh removed before it was acted on says so, drops nothing, and
/// never drops the video that took the removed one's place; the same for a History row gone from History.
#[test]
fn a_drop_on_a_result_gone_since_says_so() {
    use crate::ipc::N4n0Command;
    use orbiters_i18n::tr;
    use orbiters_n4n0_core::menu::Page;
    let (mut person, heard) = Person::heard();
    let mut snap = (*person.snap).clone();
    snap.n4n0.can_drop = true;
    snap.n4n0.avatar_id = Some("avtr_demo".into());
    snap.n4n0.avatar_read = true;
    snap.n4n0.prop_sync = Some(1);
    snap.osc = crate::state::OscStatus { enabled: true, receiving: true, heard_lately: true, ..Default::default() }.into();
    snap.vrchat.running = true;
    person.snap = Arc::new(snap);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    person.panels.stage.host.menu.results = crate::overlay::menu_pages::sample_videos();
    person.panels.stage.host.menu.page = Page::Results;
    person.turns(2);
    // A refresh removed the first row before the press was acted on: another video stands at its place now.
    let mut refreshed = crate::overlay::menu_pages::sample_videos();
    let gone = refreshed.remove(0);
    assert!(refreshed.iter().all(|v| v.id != gone.id));
    person.panels.stage.host.menu.results = refreshed;
    let snap = person.snap.clone();
    person.panels.act(Action::VideoDrop(0), &snap, &mut super::Pressed::default());
    let drops = heard.n4n0.lock().unwrap().iter().filter(|c| matches!(c, N4n0Command::Drop { .. })).count();
    assert_eq!(drops, 0, "nothing dropped, the replacement neither");
    assert!(person.panels.drop_sent.is_none());
    assert_eq!(person.panels.facts.note.clone(), Some((tr("No card came out").to_string(), tr("This video is no longer in the list. Search again.").to_string())));
    // History: a row whose video is gone from History.
    person.panels.facts.note = None;
    person.panels.act(Action::HistoryDrop(9_999), &snap, &mut super::Pressed::default());
    assert_eq!(person.panels.facts.note.clone(), Some((tr("No card came out").to_string(), tr("This video is no longer in History.").to_string())));
}

/// The owner, nightly.48: "In the overlay, in the friend presence graph, when changing history range, it scrolls all the way down." A friend's activity opened
/// in Social stays where it is read when another period is chosen: while the new one is read (its loading placeholder, then the activity) and once it is.
#[test]
fn a_friend_s_activity_stays_where_it_is_read_when_its_period_changes() {
    use orbiters_core::launcher::{Friend, LauncherState, Presence, Source, Whereabouts};
    use orbiters_core::presence_history::{sample_heatmap, Period, PresenceHeatmap};
    use super::panels::social_sheet::{talk_max, SocialKey};
    let id = "usr_00000000-0000-4000-8000-000000000001".to_string();
    let now = 1_795_000_000;
    let publish = |person: &mut Person, hm: PresenceHeatmap| {
        let snap = Arc::make_mut(&mut person.snap);
        let mut social = (*snap.social).clone();
        social.heatmap_overlay = Some(hm);
        snap.social.set(social);
        person.turns(4);
    };
    let act = |person: &mut Person, action: Action| {
        let snap = person.snap.clone();
        person.panels.act(action, &snap, &mut super::Pressed::default());
        person.turns(3);
    };
    for at in [0.0, 30.0] {
        let mut person = Person::new();
        person.around = Some(Around::QuickMenu);
        {
            let snap = Arc::make_mut(&mut person.snap);
            let mut l = LauncherState { source: Source::SignedIn { user_id: "usr_00000000-0000-4000-8000-0000000000ff".into(), name: "Me".into() }, ..Default::default() };
            l.friends.push(Friend { id: id.clone(), name: "Friend".into(), presence: Presence::InGame, whereabouts: Whereabouts::Private, ..Default::default() });
            orbiters_core::launcher_feed::regroup(&mut l, &[]);
            snap.launcher.set(l);
        }
        publish(&mut person, sample_heatmap(&id, Period::Days90, now));
        let snap = person.snap.clone();
        person.panels.open_sheet(Sheet::Social, super::panels::social_sheet::TITLE, &snap);
        person.panels.social.open = SocialKey::Person(super::panels::share_sheet::person_key(&id));
        person.turns(3);
        act(&mut person, Action::SocialHeatmapToggle);
        assert!(person.panels.facts.social.heatmap_expanded, "the activity opened");
        let max = talk_max(&person.panels.facts);
        assert!(max > at + 40.0, "the activity is longer than the pane: {max}");
        // Read from its top, or a little way down with its periods still in view.
        (person.panels.facts.gallery_scroll, person.panels.gallery_to) = (at, at);
        person.turns(3);
        act(&mut person, Action::SocialHeatmapPeriod(Period::Days30));
        let scroll = |person: &Person| person.panels.facts.gallery_scroll;
        assert!((scroll(&person) - at).abs() < 0.5, "{at}: as it was pressed, {}", scroll(&person));
        publish(&mut person, PresenceHeatmap { person: id.clone(), period: Period::Days30, loading: true, ..Default::default() });
        assert!((scroll(&person) - at).abs() < 0.5, "{at}: while it is read, {}", scroll(&person));
        publish(&mut person, sample_heatmap(&id, Period::Days30, now));
        assert!((scroll(&person) - at).abs() < 0.5, "{at}: once read, {} of {}", scroll(&person), talk_max(&person.panels.facts));
        assert_eq!(person.panels.facts.social.heatmap.as_ref().map(|h| (h.period, h.loading)), Some((Period::Days30, false)));
    }
}

/// Batch 1227 round 7 (the owner: "show the OSC-off line outside the camera tools too"): with VRChat's OSC off, one line, in the part that is
/// up: under the camera tools while they are drawn, else in an open sheet's head, else in the Quick Menu's wing or under the wheel; never two
/// of them at once, and nothing at all while no menu is open and no camera tools are drawn. It goes everywhere once OSC is heard again.
#[cfg(test)]
mod osc_line {
    use super::*;
    use crate::overlay::orbit::panels::{self, osc_caption_for_test as osc_caption, osc_line_in, osc_off_short, osc_off_words, status_now_for_test as status_now, OscLineIn, OscOff};

    fn osc_off(person: &mut Person, off: bool) {
        let snap = Arc::make_mut(&mut person.snap);
        snap.vrchat.running = true;
        snap.settings.osc.enabled = true;
        snap.osc.vrchat_silent = off;
    }

    /// What each place says of OSC this turn: the wing, the wheel, the camera tools, the sheet's head.
    fn said(person: &Person) -> [Option<(String, String)>; 4] {
        let f = &person.panels.facts;
        let shown = |zone| person.panels.all().any(|p| p.zone == zone && p.shown);
        let camera = shown(Zone::CameraCaption).then(|| panels::camera_words(f)).flatten().filter(|w| f.camera.osc_off.is_some_and(|off| *w == osc_off_words(off)));
        [
            osc_caption(Zone::QmCaption, f).filter(|_| shown(Zone::QmCaption)),
            osc_caption(Zone::WheelCaption, f).filter(|_| shown(Zone::WheelCaption)),
            camera,
            status_now(f).filter(|_| f.sheet.is_some()).filter(|w| f.camera.osc_off.is_some_and(|off| *w == osc_off_short(off))),
        ]
    }

    fn places(person: &Person) -> usize {
        said(person).iter().filter(|w| w.is_some()).count()
    }

    #[test]
    fn the_quick_menu_s_wing_says_it_when_nothing_else_does() {
        let mut person = Person::new();
        osc_off(&mut person, true);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        assert_eq!(osc_line_in(&person.panels.facts), Some(OscLineIn::Caption));
        assert_eq!(said(&person)[0], Some(osc_off_short(OscOff::Vrchat)), "the wing: the steps");
        assert_eq!(places(&person), 1, "{:?}", said(&person));
    }

    #[test]
    fn the_wheel_says_it_in_one_short_line() {
        let mut person = Person::new();
        osc_off(&mut person, true);
        person.around = Some(Around::Wheel);
        person.turns(3);
        assert_eq!(said(&person)[1], Some(osc_off_short(OscOff::Vrchat)));
        assert_eq!(places(&person), 1, "{:?}", said(&person));
    }

    /// The real session of 2026-12-21: a menu's first openings show how to use it, in the same place, and the line never showed.
    #[test]
    fn it_goes_before_the_first_openings_hint() {
        let mut person = Person::new();
        for (around, zone) in [(Around::QuickMenu, Zone::QmCaption), (Around::Wheel, Zone::WheelCaption)] {
            person.around = Some(around);
            for off in [true, false] {
                osc_off(&mut person, off);
                person.turns(3);
                person.panels.facts.hint = Some(("Your tools", "Point at one"));
                let words = panels::caption_words_for_test(zone, &person.panels.facts);
                let hint = Some((orbiters_i18n::tr("Your tools").to_string(), orbiters_i18n::tr("Point at one").to_string()));
                assert_eq!(words, if off { Some(osc_off_short(OscOff::Vrchat)) } else { hint }, "{zone:?}");
            }
        }
    }

    #[test]
    fn under_the_camera_tools_while_they_are_drawn_and_nowhere_else() {
        let mut person = Person::new();
        osc_off(&mut person, true);
        person.around = Some(Around::Camera);
        person.turns(3);
        assert!(person.panels.facts.camera_words_here, "the camera's words are up");
        assert_eq!(osc_line_in(&person.panels.facts), Some(OscLineIn::Camera));
        assert_eq!(said(&person)[2], Some(osc_off_words(OscOff::Vrchat)));
        assert_eq!(places(&person), 1, "{:?}", said(&person));
    }

    #[test]
    fn an_open_sheet_s_head_says_it_and_the_wing_beside_it_does_not() {
        let mut person = Person::new();
        osc_off(&mut person, true);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::All);
        person.turns(3);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::All));
        assert_eq!(osc_line_in(&person.panels.facts), Some(OscLineIn::Sheet));
        assert_eq!(said(&person)[3], Some(osc_off_short(OscOff::Vrchat)), "the head's one line");
        assert_eq!(said(&person)[0], None, "the wing stays quiet beside it (its side tiles stay)");
        assert_eq!(places(&person), 1, "{:?}", said(&person));
    }

    /// No popup: with OSC off and no N4N0 or VRChat menu open and no camera tools drawn, nothing of N4N0 shows at all.
    #[test]
    fn nothing_appears_by_itself_while_no_menu_is_open() {
        let mut person = Person::new();
        osc_off(&mut person, true);
        person.around = None;
        for _ in 0..30 {
            let handed = turn_sized(&mut person.panels, &person.snap, None, 0, 0.011, 1.0);
            assert!(handed.is_empty(), "nothing painted: {handed:?}");
            assert_eq!(person.panels.all().filter(|p| p.shown).map(|p| p.zone).collect::<Vec<_>>(), Vec::<Zone>::new());
        }
        assert_eq!(places(&person), 0);
    }

    /// OSC heard again: the line goes from every place at the next turn (the service's state clears within its 10 s, `controller::osc_ctl`).
    #[test]
    fn it_goes_everywhere_once_osc_is_heard_again() {
        for around in [Around::QuickMenu, Around::Wheel, Around::Camera] {
            let mut person = Person::new();
            osc_off(&mut person, true);
            person.around = Some(around);
            person.turns(3);
            assert_eq!(places(&person), 1, "{around:?}");
            osc_off(&mut person, false);
            person.turns(1);
            assert_eq!(places(&person), 0, "{around:?}: {:?}", said(&person));
            assert_eq!(person.panels.facts.camera.osc_off, None);
        }
    }

    /// The same line whatever the language: whole in all five, the port's number in it.
    #[test]
    fn its_words_are_whole_in_every_language() {
        use orbiters_i18n::Language;
        let english = |off| orbiters_i18n::in_language(Language::En, || (osc_off_words(off), osc_off_short(off), panels::osc_off_state(off)));
        for lang in Language::ALL {
            orbiters_i18n::in_language(lang, || {
                for off in [OscOff::Vrchat, OscOff::VrchatPortTaken(9000), OscOff::Orbiters] {
                    let ((head, line), (_, short), state) = (osc_off_words(off), osc_off_short(off), panels::osc_off_state(off));
                    for words in [&head, &line, &short, &state] {
                        assert!(!words.is_empty() && !words.contains('{') && !words.contains('\u{2026}'), "{lang:?} {off:?}: {words}");
                    }
                    if let OscOff::VrchatPortTaken(_) = off {
                        assert!(line.contains("9000") && short.contains("9000") && state.contains("9000"), "{lang:?}");
                    }
                    let (en_words, _, en_state) = english(off);
                    if lang != Language::En {
                        assert_ne!(head, en_words.0, "{lang:?} {off:?}: translated");
                        assert_ne!(state, en_state, "{lang:?} {off:?}: translated");
                    }
                }
            });
        }
    }
}

/// Captures in 3D or not made yet, as the gallery's list has them, newest first.
fn captures(of: &[(&str, &str, bool)]) -> Vec<super::LoadedRecent> {
    let each = |(i, (dir, world, has_view)): (usize, &(&str, &str, bool))| {
        let key = std::path::PathBuf::from(dir);
        super::LoadedRecent {
            source: crate::worlds::Picture::Session(key.clone()),
            key,
            world_id: String::new(),
            title: (*world).into(),
            image: None,
            asked: false,
            has_view: *has_view,
            session: true,
            picture: true,
            video: None,
            taken: 1_700_000_000 - i as u64,
            modified: 1_700_000_000,
            aspect: 16.0 / 9.0,
            at: None,
        }
    };
    of.iter().enumerate().map(each).collect()
}

/// Batch 1222: on a screen, the 3D picture just taken is seen from its own button: the gallery opens, and it on that as soon as the list has it, though its 3D is still
/// being made; how far that is shows, and once it is made it turns there by itself. In a headset, or with nothing making it, a press on one with no 3D opens nothing.
#[test]
fn a_capture_just_taken_is_seen_on_the_sheet_from_its_making_to_its_3d() {
    fn older(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        captures(&[("sessions/old", "Sky Dream", true)])
    }
    fn taken(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        captures(&[("sessions/new", "Palm Bay", false), ("sessions/old", "Sky Dream", true)])
    }
    fn made(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        captures(&[("sessions/new", "Palm Bay", true), ("sessions/old", "Sky Dream", true)])
    }
    let mut person = Person::new();
    let mut snap = (*person.snap).clone();
    snap.n4n0.desktop_mode = true;
    let mut job = crate::state::ReconstructionJob::new("sessions/new".into(), false);
    job.progress = 0.25;
    snap.reconstruction = Some(job);
    person.snap = Arc::new(snap);
    person.panels.recents.lister = Some(older);
    person.around = Some(Around::QuickMenu);
    person.turns(3);

    let snap = person.snap.clone();
    person.panels.show_capture("sessions/new".into(), &snap);
    person.turns_until("the list from before it", |p| p.panels.recents.loaded.len() == 1);
    person.turns(2);
    assert_eq!((person.panels.facts.sheet, person.panels.facts.opened), (Some(Sheet::Pictures), None), "the gallery, until the list has it");
    person.panels.recents.lister = Some(taken);
    person.library = 1;
    person.turns_until("it opens", |p| p.panels.facts.opened.is_some());
    person.turns(2);
    assert_eq!(person.panels.facts.recent.get(0).map(|t| t.title.as_str()), Some("Palm Bay"));
    assert_eq!(person.panels.facts.opened, Some(0));
    assert_eq!(person.panels.facts.recent_making, [(0, Some(0.25))]);
    assert!(person.panels.sheet_view.is_none(), "nothing to turn yet");
    person.panels.recents.lister = Some(made);
    person.library = 2;
    person.turns_until("its 3D in its place", |p| p.panels.sheet_view.is_some());
    assert_eq!(person.panels.facts.opened, Some(0));

    // Back to the gallery: it stays there, and is not opened again.
    person.press(Action::Back);
    person.turns(5);
    assert_eq!((person.panels.facts.opened, person.panels.sheet_view.is_some(), person.panels.to_show.is_some()), (None, false, false));

    // With nothing making it, a press on one with no 3D opens nothing, on a screen as in a headset.
    person.panels.recents.lister = Some(taken);
    person.library = 3;
    let mut snap = (*person.snap).clone();
    snap.reconstruction = None;
    person.snap = Arc::new(snap);
    person.turns_until("the list again", |p| p.panels.facts.recent.get(0).is_some_and(|t| t.kind == super::panels::RecentKind::NoView));
    person.turns(2);
    person.press(Action::Capture(0));
    person.turns(2);
    assert_eq!(person.panels.facts.opened, None);
}

/// Asked for and never listed (deleted meanwhile, another library's), it is waited for a moment and no more; another page opened meanwhile is not taken over.
#[test]
fn a_capture_that_never_comes_is_not_waited_for_on_another_page() {
    fn none(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::LoadedRecent> {
        Vec::new()
    }
    let mut person = Person::new();
    person.panels.recents.lister = Some(none);
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    let snap = person.snap.clone();
    person.panels.show_capture("sessions/gone".into(), &snap);
    person.turns(3);
    assert!(person.panels.to_show.is_some());
    person.panels.open_sheet(Sheet::Settings, "Settings", &snap);
    person.turns(3);
    assert_eq!((person.panels.facts.sheet, person.panels.to_show.is_some()), (Some(Sheet::Settings), false));
}

mod backspace_held;
#[cfg(windows)]
mod first_person_video;
mod problem_report;
#[cfg(windows)]
mod pictures_alive;

#[cfg(target_os = "macos")]
#[test]
fn mac_results_and_history_send_one_play_each_to_the_window() {
    let (mut person, heard) = Person::heard();
    person.panels.worlds_here = false;
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.panels.history.stand_in(super::panels::history_sheet::sample(40, 1_800_000_000));
    person.press(Action::Page(Target::YouTube));
    person.turns(2);
    let videos = crate::overlay::menu_pages::sample_videos();
    let first = crate::hand_player::page_asking(&videos[0].id, &videos[0].title);
    person.panels.stage.host.menu.results = videos;
    person.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::Results;
    person.turns(2);
    person.press(Action::VideoPlay(0));
    person.turns(2);
    person.press(Action::VideoHistory);
    person.turns(2);
    person.press(Action::HistoryPlay(1));
    person.turns(2);
    let pages = heard.pages.lock().unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0], first);
    assert!(pages[1].starts_with("hand-player:sample00038\t"));
    assert!(person.panels.hand_asked.is_none());
}
