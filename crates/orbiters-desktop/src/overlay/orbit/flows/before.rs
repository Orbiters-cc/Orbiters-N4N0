//! Our own menus before VRChat has any (batch 1264, part C), as `vr` has them turn by turn: what stands on them and where, what a laser
//! presses, and that nothing of them is left once VRChat's own are there.
use super::*;
use crate::overlay::orbit::before::{Page, Pick, Shown, Worn};
use crate::overlay::orbit::vr::{own_menu, own_places, quick_menu_places, switched_off, wheel_place, Open};
use orbiters_core::settings::OrbitSettings;

const TRACKERS: Worn = Worn { avatar: true, mirror: false, trackers: true, calibrating: false };

fn own_turn(p: &mut Person, open: Open, worn: Worn, page: Page) {
    let snap = p.snap.clone();
    let menu = own_menu(open);
    let mut places: Vec<Placed> = match open {
        Open::QuickMenu(hand) => quick_menu_places(hand),
        Open::Wheel(_) => Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect(),
        Open::Closed => Vec::new(),
    };
    own_places(open, &mut places);
    let first = p.panels.open_menu() != menu;
    p.panels.set_before(Some(Shown { worn, page, lit: None, row: matches!(open, Open::QuickMenu(_)), ways: snap.steamvr.space.calibrates() }));
    p.panels.way_back(menu, &mut places);
    p.panels.takeover_place = Some(sized(Zone::Takeover, 1.0));
    p.panels.back_place = Some(sized(Zone::SheetBack, 1.0));
    p.panels.set_open(menu, places, &snap);
    if first && menu == Some(Around::QuickMenu) {
        p.panels.open_launcher(&snap);
    }
    p.panels.follow(&snap, 0);
    p.panels.menu_turn(&snap);
    p.panels.step_springs(0.1);
    p.panels.paint(&snap, |_, _| {});
}

fn headset() -> Person {
    let mut p = Person::new();
    let snap = Arc::make_mut(&mut p.snap);
    snap.steamvr.running = true;
    snap.n4n0.desktop_mode = false;
    p
}

fn zones_up(p: &Person) -> Vec<Zone> {
    p.panels.all().filter(|p| p.shown).map(|p| p.zone).collect()
}

fn press_own(p: &mut Person, pick: Pick) -> bool {
    let snap = p.snap.clone();
    let on = p.find(Action::Before(pick)).unwrap_or_else(|| panic!("no {pick:?}"));
    p.panels.hover(Some(on));
    let pressed = p.panels.press(&snap).clicked;
    p.panels.release();
    p.panels.run_pending(&snap);
    p.panels.hover(None);
    pressed
}

#[test]
fn the_wheel_stands_in_the_ring_with_nothing_that_needs_vrchat() {
    let mut p = headset();
    // Hidden round VRChat's wheel, the ring has no wheel of VRChat's to be hidden from here.
    Arc::make_mut(&mut p.snap).settings.orbit.hidden_wheel = true;
    for _ in 0..3 {
        own_turn(&mut p, Open::Wheel(1), TRACKERS, Page::First);
    }
    let up = zones_up(&p);
    for zone in [Zone::WheelMenu, Zone::WheelAll, Zone::WheelYouTube, Zone::WheelPlaying] {
        assert!(up.contains(&zone), "{zone:?} of {up:?}");
    }
    for zone in [Zone::WheelHide, Zone::WheelVeil, Zone::BloomPeople, Zone::BloomWorld] {
        assert!(!p.panels.all().any(|p| p.zone == zone), "{zone:?}");
    }
    assert!(press_own(&mut p, Pick::Mirror));
    assert_eq!(p.panels.before_picked, [Pick::Mirror]);
    // Without trackers there is nothing to line up.
    for (avatar, mirror) in [(true, true), (false, false)] {
        for _ in 0..2 {
            own_turn(&mut p, Open::Wheel(1), Worn { avatar, ..Default::default() }, Page::First);
        }
        assert!(p.find(Action::Before(Pick::Calibrate)).is_none());
        // With no avatar there is nobody in a mirror.
        assert_eq!(p.find(Action::Before(Pick::Mirror)).is_some(), mirror, "avatar {avatar}");
    }
}

/// Turns of our own Quick Menu, at the pace a page of it is drawn at.
fn home_turns(p: &mut Person, turns: usize) {
    for _ in 0..turns {
        own_turn(p, Open::QuickMenu(0), TRACKERS, Page::First);
        std::thread::sleep(crate::overlay::booster::panel_pace() + Duration::from_millis(1));
    }
}

/// Our own Quick Menu open on Home, its entrance over.
fn on_home() -> Person {
    orbiters_ui::widgets::watch_controls();
    let mut p = headset();
    home_turns(&mut p, 40);
    assert_eq!(p.panels.facts.sheet, Some(Sheet::Launcher), "with no press");
    p
}

/// The laser on Home's control of that name: pressed there and let go.
fn press_home(p: &mut Person, label: &str) {
    let at = p.panels.launcher.as_ref().and_then(|page| page.control(label)).unwrap_or_else(|| panic!("no {label} on Home")).center();
    let snap = p.snap.clone();
    let page = p.panels.all().count() - 1;
    for step in 0..4 {
        p.panels.hover(Some((page, at)));
        match step {
            1 => assert!(!p.panels.press(&snap).clicked, "it clicks by what was pressed on it"),
            2 => p.panels.release(),
            _ => {}
        }
        p.panels.run_pending(&snap);
        home_turns(p, 1);
    }
    p.panels.hover(None);
    assert!(p.panels.take_launcher_press(), "{label} clicked");
    home_turns(p, 3);
}

/// Batch 1291 (the owner: "make it so the main quick menu is the launcher screen (that we see in the N4N0 window in SteamVR) instead of the All
/// tools"): on the page our own Quick Menu opens with, All tools is whole within it with nothing scrolled, one press away, and the menu opened
/// again starts on Home. The VR settings are in the row under it and no longer on it (batch 1308, the owner), nor is its title or a way to play
/// on the computer's screen.
#[test]
fn our_quick_menu_opens_on_home_with_all_tools_one_press_away() {
    let mut p = on_home();
    assert!(p.panels.launcher.is_some(), "the page is Home");
    let page = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 576.0));
    let on = |p: &Person, label: &str| p.panels.launcher.as_ref().and_then(|home| home.control(label));
    let at = on(&p, "All tools").expect("All tools is on it");
    assert!(page.contains_rect(at), "All tools is seen at once: {at:?}");
    for gone in ["VR settings", "Play in Desktop"] {
        assert_eq!(on(&p, gone), None, "{gone}");
    }
    press_row(&mut p, Action::Page(Target::Tracking));
    assert_eq!(p.panels.facts.sheet, Some(Sheet::Tracking), "straight on the VR settings");
    // Closed and opened again, the menu starts on Home.
    let snap = p.snap.clone();
    p.panels.set_open(None, Vec::new(), &snap);
    home_turns(&mut p, 40);
    assert_eq!(p.panels.facts.sheet, Some(Sheet::Launcher));
    press_home(&mut p, "All tools");
    assert_eq!(p.panels.facts.sheet, Some(Sheet::All));
}

/// What stands in the row under the page.
fn row(p: &Person) -> Vec<Action> {
    p.panels.all().find(|p| p.zone == Zone::QmBefore && p.shown).expect("the row").items.iter().map(|i| i.action).collect()
}

/// The laser on a button of the row under the page.
fn press_row(p: &mut Person, action: Action) {
    let snap = p.snap.clone();
    let on = p.panels.all().position(|p| p.zone == Zone::QmBefore).and_then(|panel| {
        let item = p.panels.all().nth(panel)?.items.iter().find(|i| i.action == action)?;
        Some((panel, item.rect.center()))
    });
    p.panels.hover(Some(on.unwrap_or_else(|| panic!("no {action:?} in the row"))));
    assert!(p.panels.press(&snap).clicked, "{action:?}");
    p.panels.release();
    p.panels.run_pending(&snap);
    p.panels.hover(None);
    for _ in 0..3 {
        own_turn(p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
}

/// Batch 1295 (the owner: "The VR settings tab is still not reachable easily"): the VR settings stand in the row under the page, right of the
/// mirror and the calibration, whatever page is open, and are not in All tools' grid a second time. The wheel has no such row: its All tools keeps them.
#[test]
fn the_vr_settings_are_one_press_away_from_every_page() {
    let mut p = headset();
    let settings = Action::Page(Target::Tracking);
    for page in [None, Some(Action::All), Some(Action::Pictures), Some(Action::Settings), Some(settings)] {
        for _ in 0..3 {
            own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
        }
        if let Some(page) = page {
            let snap = p.snap.clone();
            p.panels.act(page, &snap, &mut super::super::Pressed::default());
            for _ in 0..3 {
                own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
            }
        }
        assert_eq!(row(&p).last(), Some(&settings), "on {page:?}");
        if page == Some(Action::All) {
            let tools = &p.panels.takeover.as_ref().unwrap().items;
            assert!(!tools.is_empty() && !tools.iter().any(|i| i.action == settings), "once is enough");
        }
        press_row(&mut p, settings);
        assert_eq!((p.panels.facts.sheet, p.panels.facts.space.page), (Some(Sheet::Tracking), super::super::panels::SpacePage::Cards), "from {page:?}");
    }
    // One person at a time: the next waits for this one to go.
    drop(p);
    let mut p = headset();
    for _ in 0..3 {
        own_turn(&mut p, Open::Wheel(1), TRACKERS, Page::First);
    }
    let snap = p.snap.clone();
    p.panels.act(Action::All, &snap, &mut super::super::Pressed::default());
    for _ in 0..3 {
        own_turn(&mut p, Open::Wheel(1), TRACKERS, Page::First);
    }
    assert!(p.panels.takeover.as_ref().is_some_and(|t| t.items.iter().any(|i| i.action == settings)));
}

/// "Calibrate trackers" is where the three calibrations are chosen from, and only the avatar's own where the trackers' space has none to do. A way
/// chosen there is asked for, and the page that guides it is the one there is.
#[test]
fn calibrate_trackers_opens_the_choice_and_a_way_chosen_there_begins() {
    use super::super::panels::{SpacePage, SpacePick};
    use crate::vr_space::{Ask, Calibration};
    let mut p = headset();
    Arc::make_mut(&mut p.snap).steamvr.space.calibration = Calibration::Ready;
    for ask in [Ask::Calibrate, Ask::Shake] {
        for _ in 0..3 {
            own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
        }
        press_row(&mut p, Action::Before(Pick::Trackers));
        assert_eq!((p.panels.facts.sheet, p.panels.facts.space.page), (Some(Sheet::Tracking), SpacePage::Ways));
        assert!(p.panels.before_picked.is_empty(), "nothing is calibrated by opening it");
        let way = |p: &Person| p.panels.takeover.as_ref().unwrap().items.iter().find(|i| matches!(i.action, Action::Set(super::super::panels::Pick::Space(SpacePick::Ask(a))) if a == ask)).map(|i| i.action);
        let chosen = way(&p).unwrap_or_else(|| panic!("no {ask:?}"));
        let snap = p.snap.clone();
        p.panels.act(chosen, &snap, &mut super::super::Pressed::default());
        for _ in 0..3 {
            own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
        }
        assert_eq!(p.panels.facts.space.page, SpacePage::Cards, "where it is guided");
    }
    // One under way: the same button leads to it, and not to another choice.
    Arc::make_mut(&mut p.snap).steamvr.space.calibration = Calibration::Looking;
    own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    press_row(&mut p, Action::Before(Pick::Trackers));
    assert_eq!(p.panels.facts.space.page, SpacePage::Cards);
    // Nothing of a second system there: the row's button fits the avatar at once, by that name.
    Arc::make_mut(&mut p.snap).steamvr.space.calibration = Calibration::OneSystem;
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    assert!(!row(&p).contains(&Action::Before(Pick::Trackers)));
    press_row(&mut p, Action::Before(Pick::Calibrate));
    assert_eq!(p.panels.before_picked, [Pick::Calibrate]);
}

/// The stick scrolls Home as every other page, wherever the laser is; and once the menus have been closed a while nothing of Home is kept.
#[test]
fn home_scrolls_with_the_stick_and_goes_with_the_menus() {
    let mut p = on_home();
    // Somebody signed in: Where, Play and the profile stand over the features. (Without them the whole of Home fits since batch 1308.)
    // A state of its own, as the service publishes one: the page is drawn again for a new one.
    let mut signed_in = (*p.snap).clone();
    signed_in.launcher = orbiters_core::launcher::sample().into();
    p.snap = Arc::new(signed_in);
    home_turns(&mut p, 40);
    let place = |p: &Person| p.panels.launcher.as_ref().unwrap().control("All tools").map(|r| r.top());
    let before = place(&p).expect("All tools");
    let snap = p.snap.clone();
    p.panels.stick(-1.0, 0.1, &snap);
    home_turns(&mut p, 20);
    assert!(place(&p).is_none_or(|now| now < before - 20.0), "pulled, what is lower comes: {before} then {:?}", place(&p));
    p.panels.set_open(None, Vec::new(), &snap);
    p.panels.evict_idle_caches(false);
    assert!(p.panels.launcher.is_none(), "its picture, its fonts and its page are given back");
}

#[test]
fn the_quick_menu_opens_with_the_side_tiles_and_the_mirror() {
    let mut p = headset();
    Arc::make_mut(&mut p.snap).settings.orbit.hidden = true;
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    assert_eq!(p.panels.facts.sheet, Some(Sheet::Launcher), "with no press");
    let snap = p.snap.clone();
    p.panels.act(Action::All, &snap, &mut super::super::Pressed::default());
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    assert_eq!(p.panels.facts.sheet, Some(Sheet::All), "All tools one press away");
    let up = zones_up(&p);
    for zone in [Zone::Takeover, Zone::SheetBack, Zone::QmBefore, Zone::WingWorlds, Zone::WingYouTube, Zone::WingInstances, Zone::WingPictures, Zone::WingTalk, Zone::WingAll, Zone::WingPlaying] {
        assert!(up.contains(&zone), "{zone:?} of {up:?}");
    }
    assert!(!p.panels.all().any(|p| p.zone == Zone::SheetPeek), "nothing of VRChat's lies under it to reach");
    assert!(p.find(Action::Peek).is_none());
    // What is VRChat's alone is nowhere; Fast walk's side tile is the mirror's.
    let page = |p: &Person, action| p.panels.takeover.as_ref().is_some_and(|t| t.items.iter().any(|i| i.action == action));
    assert!(!page(&p, Action::FastWalk) && !page(&p, Action::Page(Target::WorldFeedback)));
    assert!(!page(&p, Action::Translate) && page(&p, Action::Settings));
    assert!(p.find(Action::FastWalk).is_none());
    let tile = p.panels.all().find(|p| p.zone == Zone::WingTalk).unwrap();
    assert_eq!(tile.items.iter().map(|i| i.action).collect::<Vec<_>>(), [Action::Before(Pick::Mirror)]);
    let walks = p.panels.facts.fast_walk;
    let mut out = super::super::Pressed::default();
    let snap = p.snap.clone();
    p.panels.act(Action::FastWalk, &snap, &mut out);
    assert_eq!(p.panels.facts.fast_walk, walks);
    assert!(press_own(&mut p, Pick::Calibrate));
    assert_eq!(p.panels.before_picked, [Pick::Calibrate]);
}

/// The laser on Media's card of All tools: the page turns, and stays turned while the menu does.
#[test]
fn a_card_of_all_tools_turns_the_page_of_our_own_menu() {
    let mut p = headset();
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    let snap = p.snap.clone();
    p.panels.act(Action::All, &snap, &mut super::super::Pressed::default());
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    assert_eq!(p.panels.facts.sheet, Some(Sheet::All));
    let card = p.panels.takeover.as_ref().and_then(|t| t.items.iter().find(|i| i.action == Action::Pictures)).map(|i| i.rect.center()).expect("Media is a card of All tools");
    let snap = p.snap.clone();
    // (The side tile does the same: this is the page's own.)
    let page = p.panels.all().count() - 1;
    p.panels.hover(Some((page, card)));
    assert!(p.panels.press(&snap).clicked);
    p.panels.release();
    p.panels.run_pending(&snap);
    for _ in 0..5 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
        assert_eq!(p.panels.facts.sheet, Some(Sheet::Pictures));
    }
}

#[test]
fn nothing_of_them_is_left_once_vrchat_has_its_own() {
    for open in [Open::Wheel(0), Open::QuickMenu(1)] {
        let mut p = headset();
        for _ in 0..2 {
            own_turn(&mut p, open, TRACKERS, Page::Options);
        }
        let snap = p.snap.clone();
        p.panels.set_open(None, Vec::new(), &snap);
        p.panels.set_before(None);
        assert!(p.panels.is_empty() && p.panels.facts.sheet.is_none());
        // VRChat's own wheel and Quick Menu: only what goes round them.
        for around in [Around::Wheel, Around::QuickMenu] {
            p.around = Some(around);
            p.turns(3);
            assert!(!p.panels.all().any(|p| matches!(p.zone, Zone::WheelMenu | Zone::QmBefore)), "{open:?} then {around:?}");
            assert!(p.find(Action::Before(Pick::Mirror)).is_none());
            assert!(p.panels.facts.sheet.is_none());
        }
    }
}

/// Batch 1304: our own menus are at the two places N4N0 goes round VRChat's, so the same switches say which there are, the wheel's by its hand. What is
/// on is as whole as ever.
#[test]
fn our_own_menus_are_those_the_person_has_n4n0_round() {
    for (on, settings) in crate::where_shown::eight() {
        for hand in 0..2 {
            assert_eq!([Open::Wheel(hand), Open::QuickMenu(hand), Open::Closed].map(|open| switched_off(open, &settings.orbit)), [!on[0], !on[1], false], "{on:?}, hand {hand}");
        }
    }
    let left = OrbitSettings { wheel_right: false, ..OrbitSettings::default() };
    assert!(!switched_off(Open::Wheel(0), &left) && switched_off(Open::Wheel(1), &left));
    let mut quick = quick_menu_places(0);
    own_places(Open::QuickMenu(0), &mut quick);
    assert_eq!(quick.last().map(|p| p.zone), Some(Zone::QmBefore));
    assert_eq!(quick.len(), quick_menu_places(0).len() + 1);
}

/// In a Mac's headset nothing is offered that cannot do anything there: no Fast walk and no Translation, round VRChat's menus and in All tools, and the VR settings are the page of
/// where N4N0 shows, with no way from it to what only SteamVR has.
#[test]
fn a_macs_headset_offers_no_tool_that_does_nothing_there() {
    for mac in [false, true] {
        let mut p = headset();
        if mac {
            p.panels.in_a_macs_headset();
        }
        let snap = p.snap.clone();
        p.panels.set_open(Some(Around::QuickMenu), quick_menu_places(0), &snap);
        p.panels.takeover_place = Some(sized(Zone::Takeover, 1.0));
        p.panels.follow(&snap, 0);
        let on = |zone: Zone, facts: &super::super::panels::Facts| super::super::panels::items(zone, zone.units().size(), facts).into_iter().map(|i| i.action).collect::<Vec<_>>();
        let beside = on(Zone::WingTalk, &p.panels.facts).first().copied();
        assert_eq!(beside, Some(if mac { Action::Talk } else { Action::FastWalk }), "beside the Quick Menu");
        let tools = on(Zone::Takeover, &super::super::panels::Facts { sheet: Some(Sheet::All), ..p.panels.facts.clone() });
        assert_eq!(tools.contains(&Action::FastWalk), !mac);
        assert!(!mac || !tools.contains(&Action::Translate));
        for _ in 0..3 {
            own_turn(&mut p, Open::QuickMenu(0), Worn::default(), Page::First);
        }
        press_row(&mut p, Action::Page(Target::Tracking));
        let space: Vec<Action> = p.panels.takeover.as_ref().unwrap().items.iter().map(|i| i.action).filter(|a| matches!(a, Action::Set(super::super::panels::Pick::Space(super::super::panels::SpacePick::Page(_) | super::super::panels::SpacePick::Drag(_) | super::super::panels::SpacePick::Walk(_))))).collect();
        assert_eq!(space.is_empty(), mac, "{space:?}");
    }
}
