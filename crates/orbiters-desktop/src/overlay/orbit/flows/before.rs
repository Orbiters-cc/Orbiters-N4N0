//! Our own menus before VRChat has any (batch 1264, part C), as `vr` has them turn by turn: what stands on them and where, what a laser
//! presses, and that nothing of them is left once VRChat's own are there.
use super::*;
use crate::overlay::orbit::before::{Page, Pick, Shown, Worn};
use crate::overlay::orbit::vr::{own_menu, own_places, quick_menu_places, wheel_place, Open};
use orbiters_core::settings::OrbitSettings;

const TRACKERS: Worn = Worn { mirror: false, trackers: true, calibrating: false };

fn own_turn(p: &mut Person, open: Open, worn: Worn, page: Page) {
    let snap = p.snap.clone();
    let menu = own_menu(open);
    let mut places: Vec<Placed> = match open {
        Open::QuickMenu(hand) => quick_menu_places(hand),
        Open::Wheel(_) => Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect(),
        Open::Closed => Vec::new(),
    };
    own_places(open, &snap.settings.orbit, &mut places);
    let first = p.panels.open_menu() != menu;
    p.panels.set_before(Some(Shown { worn, page, lit: None }));
    p.panels.way_back(menu, &mut places);
    p.panels.takeover_place = Some(sized(Zone::Takeover, 1.0));
    p.panels.back_place = Some(sized(Zone::SheetBack, 1.0));
    p.panels.set_open(menu, places, &snap);
    if first && menu == Some(Around::QuickMenu) {
        p.panels.open_all_tools(&snap);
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
    own_turn(&mut p, Open::Wheel(1), Worn::default(), Page::First);
    own_turn(&mut p, Open::Wheel(1), Worn::default(), Page::First);
    assert!(p.find(Action::Before(Pick::Calibrate)).is_none());
    assert!(p.find(Action::Before(Pick::Mirror)).is_some());
}

#[test]
fn the_quick_menu_opens_as_all_tools_with_the_side_tiles_and_the_mirror() {
    let mut p = headset();
    Arc::make_mut(&mut p.snap).settings.orbit.hidden = true;
    for _ in 0..3 {
        own_turn(&mut p, Open::QuickMenu(0), TRACKERS, Page::First);
    }
    assert_eq!(p.panels.facts.sheet, Some(Sheet::All), "with no press");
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

/// Where the person has nothing of ours round VRChat's menus, our own menus are there all the same, and only they.
#[test]
fn whoever_wants_nothing_round_vrchats_still_has_menus() {
    let off = OrbitSettings { wheel: false, quick_menu: false, ..OrbitSettings::default() };
    let mut wheel: Vec<Placed> = Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect();
    own_places(Open::Wheel(0), &off, &mut wheel);
    assert_eq!(wheel.iter().map(|p| p.zone).collect::<Vec<_>>(), [Zone::WheelMenu]);
    let mut quick = quick_menu_places(0);
    own_places(Open::QuickMenu(0), &off, &mut quick);
    assert_eq!(quick.iter().map(|p| p.zone).collect::<Vec<_>>(), [Zone::QmBefore]);
}
