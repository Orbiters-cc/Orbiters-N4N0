//! The update button over the Quick Menu's tiles (batch 1264, the owner's words: "Make it possible to see and update N4N0 from the quick menu
//! overlay with a button like the one we have at the top left of the desktop window when an update is available"), as a person meets it.
use super::*;
use crate::ipc::UpdateAction;
use crate::overlay::orbit::panels::{over_the_update, update_shown, Facts, Look};
use crate::overlay::orbit::{vr, ARM_FOR, FAST_WALK_AGAIN};
use crate::state::{CaptureState, UpdateState};
use crate::update_offer::Kind;

fn ready() -> UpdateState {
    UpdateState::Ready { version: "0.4.0".into(), notes: String::new(), older: false, blocked: false }
}

fn with(desktop: bool, state: UpdateState) -> (Person, Arc<Heard>) {
    let (mut p, heard) = Person::heard();
    p.around = Some(Around::QuickMenu);
    let snap = Arc::make_mut(&mut p.snap);
    snap.steamvr.running = !desktop;
    snap.n4n0.desktop_mode = desktop;
    snap.update.state = state;
    p.turns(4);
    (p, heard)
}

/// Presses the button; the press after it comes as late as a second press of a person's own.
fn press(p: &mut Person) {
    p.press(Action::Update);
    later(p, FAST_WALK_AGAIN);
}

fn later(p: &mut Person, by: Duration) {
    p.panels.armed = p.panels.armed.and_then(|(a, at)| Some((a, at.checked_sub(by)?)));
}

fn label(p: &Person) -> &'static str {
    p.panels.facts.update.as_ref().expect("the button").label
}

#[test]
fn one_press_asks_and_only_the_second_updates() {
    let (mut p, heard) = with(false, ready());
    let asked = |heard: &Heard| heard.updates.lock().unwrap().clone();
    let calm = label(&p);
    press(&mut p);
    assert_ne!(label(&p), calm, "it asks on itself");
    assert_eq!(asked(&heard), []);
    // Not pressed again: it lets go by itself, and the next press asks again.
    later(&mut p, ARM_FOR);
    p.turn();
    assert_eq!(label(&p), calm);
    // A trigger that bounces is one press.
    p.press(Action::Update);
    p.press(Action::Update);
    assert_eq!(asked(&heard), []);
    later(&mut p, FAST_WALK_AGAIN);
    // Anything else pressed lets it go (Quit everything is Windows' only).
    if cfg!(windows) {
        p.press(Action::QuitAll);
        p.press(Action::QuitCancel);
        p.turn();
        press(&mut p);
        assert_eq!(asked(&heard), []);
    }
    press(&mut p);
    assert_eq!(asked(&heard), [UpdateAction::Restart { now: false }]);
    // Said at once, before the service answers; a press on it does nothing more.
    assert_eq!(p.panels.facts.update.as_ref().unwrap().kind, Kind::Restarting);
    press(&mut p);
    press(&mut p);
    assert_eq!(asked(&heard).len(), 1);
    // Windows refused its setup: said on the button.
    Arc::make_mut(&mut p.snap).update.state = UpdateState::Ready { version: "0.4.0".into(), notes: String::new(), older: false, blocked: true };
    p.turns(2);
    assert_eq!(p.panels.facts.update.as_ref().unwrap().kind, Kind::SetupBlocked);
    press(&mut p);
    press(&mut p);
    assert_eq!(asked(&heard).len(), 1);
}

#[test]
fn it_waits_for_the_recording_and_says_so() {
    let (mut p, heard) = with(false, ready());
    Arc::make_mut(&mut p.snap).capture.state = CaptureState::Recording;
    p.turns(2);
    press(&mut p);
    press(&mut p);
    assert_eq!(*heard.updates.lock().unwrap(), [UpdateAction::Restart { now: false }]);
    let offer = p.panels.facts.update.clone().unwrap();
    assert!(offer.kind == Kind::Waiting && offer.tip.contains("the recording"), "{offer:?}");
    // The service has it: the same.
    Arc::make_mut(&mut p.snap).update.restart_when_idle = true;
    p.turns(2);
    assert_eq!(p.panels.facts.update.as_ref(), Some(&offer));
}

/// It is there only while there is an update, moves none of the others, and is painted again only as what it says changes.
#[test]
fn it_comes_and_goes_without_moving_anything_and_costs_nothing_at_rest() {
    for desktop in [false, true] {
        let (mut p, _) = with(desktop, UpdateState::Idle);
        let others = |p: &Person| p.panels.all().filter(|p| !matches!(p.zone, Zone::QmUpdate | Zone::QmCaption)).map(|p| (p.zone, p.placed.rect)).collect::<Vec<_>>();
        assert!(p.find(Action::Update).is_none());
        let before = others(&p);
        let to = |p: &mut Person, fraction: f32| Arc::make_mut(&mut p.snap).update.state = UpdateState::Downloading { version: "0.4.0".into(), fraction };
        to(&mut p, 0.11);
        p.turns(40);
        assert!(p.find(Action::Update).is_some());
        assert_eq!(others(&p), before);
        let painted = |p: &mut Person| turn_sized(&mut p.panels, &p.snap, p.around, 0, 0.011, 1.0).into_iter().map(|(zone, ..)| zone).collect::<Vec<_>>();
        assert_eq!(painted(&mut p), [], "at rest");
        to(&mut p, 0.14);
        assert_eq!(painted(&mut p), [], "three percent more says nothing new");
        to(&mut p, 0.16);
        assert!(painted(&mut p).contains(&Zone::QmUpdate));
        Arc::make_mut(&mut p.snap).update.state = UpdateState::Idle;
        p.turns(2);
        assert!(p.find(Action::Update).is_none());
        assert_eq!(others(&p), before);
    }
}

/// Each thing the button can say, in the language set.
fn every_offer() -> Vec<crate::update_offer::Offer> {
    let version = || "0.10.12-nightly.40".to_string();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    let ready = |blocked| UpdateState::Ready { version: version(), notes: String::new(), older: false, blocked };
    let mut all = Vec::new();
    let mut say = |snap: &Snapshot, armed: bool| all.push(crate::update_offer::in_the_menus(snap, None, armed).expect("the button"));
    for state in [ready(false), ready(true), UpdateState::Downloading { version: version(), fraction: 1.0 }, UpdateState::Restarting { version: version(), notes: String::new(), older: false }] {
        snap.update.state = state;
        say(&snap, false);
        say(&snap, true);
    }
    snap.update.state = UpdateState::Failed { message: String::new() };
    snap.update.download_failed = Some(version());
    say(&snap, false);
    snap.update.state = ready(false);
    snap.capture.state = crate::state::CaptureState::Recording;
    say(&snap, false);
    snap.update.restart_when_idle = true;
    say(&snap, false);
    snap.update.to_move = true;
    say(&snap, false);
    all
}

/// On either hand of a headset and in every window of a screen: on no other part, the caption's words over it, and its words whole in every
/// language and either look.
#[test]
fn its_words_fit_and_it_lies_on_nothing() {
    let offer = |kind, label| crate::update_offer::Offer { kind, label, tip: String::new(), fraction: Some(0.4) };
    let screens = [egui::vec2(1280.0, 720.0), egui::vec2(1920.0, 1080.0), egui::vec2(1000.0, 900.0), egui::vec2(800.0, 800.0)];
    let headset = Facts { vr_close: true, update: Some(offer(Kind::Ready, "Update")), ..Facts::default() };
    let screen = Facts { desktop: true, vr_close: false, ..headset.clone() };
    let mut laid: Vec<(String, Facts, Vec<Placed>)> = [0, 1].map(|hand| (format!("hand {hand}"), headset.clone(), vr::quick_menu_places(hand))).into();
    laid.extend(screens.map(|c| (format!("{c:?}"), screen.clone(), zones::layout(Around::QuickMenu, c))));
    let mut cut = std::collections::BTreeSet::new();
    for (what, facts, mut places) in laid {
        places.retain(|p| !p.zone.only_while_needed() || crate::overlay::orbit::panels::needed(p.zone, &facts));
        if places.iter().any(|p| p.zone == Zone::QmStrip) {
            assert!(!places.iter().any(|p| p.zone == Zone::QmUpdate), "{what}: the strip has its own");
            continue;
        }
        let was = places.iter().find(|p| p.zone == Zone::QmCaption).unwrap().rect;
        over_the_update(&mut places, &facts);
        let button = *places.iter().find(|p| p.zone == Zone::QmUpdate).unwrap_or_else(|| panic!("{what}: no button"));
        for other in places.iter().filter(|p| !matches!(p.zone, Zone::QmUpdate | Zone::QmCaption)) {
            // On a screen the wing's name part is empty: its caption has it ([`panels::paint`]).
            assert!(!other.rect.intersects(button.rect) || (facts.desktop && other.zone == Zone::WingName), "{what}: on {:?}", other.zone);
        }
        let caption = places.iter().find(|p| p.zone == Zone::QmCaption).unwrap().rect;
        assert!(caption.bottom() == was.bottom() && caption.top() <= was.top(), "{what}: {caption:?} {was:?}");
        let items = crate::overlay::orbit::panels::items(Zone::QmUpdate, button.logical(), &facts);
        assert_eq!(items.len(), 1, "{what}");
        assert_eq!(items[0].look, Look::Update);
        let pill = crate::overlay::orbit::panels::update_pill(items[0].rect, &facts);
        assert!(pill.width() > 110.0 && pill.height() >= 29.0, "{what}: {pill:?}");
        // Its words clear of it, the beta's row between it and the tiles in a headset.
        let foot = if facts.desktop { 0.0 } else { crate::overlay::orbit::panels::BETA_ROW } + crate::overlay::orbit::panels::update_row(&facts);
        let gap = (button.rect.top() - (caption.bottom() - foot * button.unit)) / button.unit;
        assert!((3.0..9.0).contains(&gap), "{what}: {gap} from its words to it");
        let high = caption.height() / button.unit - foot;
        for language in orbiters_i18n::Language::ALL {
            for retro in [false, true] {
                crate::overlay::orbit::panels::look::set_retro_for_test(retro);
                orbiters_i18n::in_language(language, || {
                    let mut canvas = crate::overlay::Canvas::new(64, 64);
                    for offer in every_offer() {
                        let (mut label, mut tip) = (false, false);
                        canvas.paint(0.0, |p| {
                            label = crate::overlay::orbit::panels::update_words_cut(p, pill, &offer);
                            tip = crate::overlay::orbit::panels::words_left_layout(p, 162.0 - 20.0, high, offer.label, &offer.tip, facts.desktop, crate::overlay::orbit::panels::UPDATE_ROWS).1.elided;
                        });
                        if label {
                            cut.insert(format!("{language:?}, screen {}, retro {retro}: the button's {:?}", facts.desktop, offer.label));
                        }
                        if tip {
                            cut.insert(format!("{language:?}, screen {}, retro {retro}: the words {:?}", facts.desktop, offer.tip));
                        }
                    }
                });
                crate::overlay::orbit::panels::look::set_retro_for_test(false);
            }
        }
    }
    assert!(cut.is_empty(), "{} cut:\n{}", cut.len(), cut.iter().cloned().collect::<Vec<_>>().join("\n"));
    // Hidden tiles, and Quit everything asking right there: none.
    assert!(update_shown(&headset) && !update_shown(&Facts { hidden: true, ..headset.clone() }) && !update_shown(&Facts::default()));
    let mut quitting = headset;
    quitting.corner.armed = Some(Action::QuitAll);
    assert_eq!(update_shown(&quitting), !cfg!(windows));
}

/// In the strip it is under N4N0's mark, and its first press is said in the caption's line, as it has no room for words of its own.
#[test]
fn in_the_strip_it_is_under_the_mark() {
    let facts = Facts { strip_caption: true, ..with(true, ready()).0.panels.facts.clone() };
    let items = crate::overlay::orbit::panels::items(Zone::QmStrip, Zone::QmStrip.units().size(), &facts);
    let button = items.iter().find(|i| i.action == Action::Update).expect("the button");
    assert!(items.iter().filter(|i| i.action != Action::Update).all(|i| !i.rect.intersects(button.rect)));
    let (first, second) = crate::overlay::orbit::panels::caption(Action::Update, &facts).unwrap();
    assert!(!first.is_empty() && second.contains("0.4.0"));
    // Whole, in every language and either look, where a window as wide as 16:9 has them and under the strip of a narrow one.
    let mut cut = std::collections::BTreeSet::new();
    for size in [egui::vec2(274.0, 52.0), egui::vec2(600.0, 30.0)] {
        for (language, retro) in orbiters_i18n::Language::ALL.into_iter().flat_map(|l| [(l, false), (l, true)]) {
            crate::overlay::orbit::panels::look::set_retro_for_test(retro);
            orbiters_i18n::in_language(language, || {
                let mut canvas = crate::overlay::Canvas::new(64, 64);
                for offer in every_offer() {
                    canvas.paint(0.0, |p| {
                        if crate::overlay::orbit::panels::update_words_in_strip(p, size, offer.label, &offer.tip).elided {
                            cut.insert(format!("{language:?}, retro {retro}, {size:?}: {}: {}", offer.label, offer.tip));
                        }
                    });
                }
            });
            crate::overlay::orbit::panels::look::set_retro_for_test(false);
        }
    }
    assert!(cut.is_empty(), "{} cut:\n{}", cut.len(), cut.iter().cloned().collect::<Vec<_>>().join("\n"));
}

/// Batch 1308: Quit everything, pressed before VRChat runs, asks about SteamVR (and Virtual Desktop) alone; VRChat is listed once it runs.
#[cfg(windows)]
#[test]
fn quit_everything_lists_only_what_runs() {
    use crate::overlay::orbit::panels::{items, quit_expand};
    use crate::parts::quit_all::{Selection, Stage};
    let (mut p, _) = with(false, UpdateState::Idle);
    Arc::make_mut(&mut p.snap).vrchat.running = false;
    p.turns(2);
    let listed = |p: &Person| {
        let facts = &p.panels.facts;
        let size = quit_expand::size(crate::overlay::orbit::zones::QM_QUIT, facts.corner.running);
        items(Zone::QmQuit, size, facts).iter().filter_map(|i| if let Action::QuitStage(s) = i.action { Some(s) } else { None }).collect::<Vec<_>>()
    };
    p.press(Action::QuitAll);
    p.turn();
    assert_eq!(listed(&p), [Stage::SteamVr]);
    assert_eq!(p.panels.quit_selection, Selection { steamvr: true, ..Default::default() });
    assert_eq!(quit_expand::armed_line(&p.panels.facts), "SteamVR");
    p.press(Action::QuitCancel);
    Arc::make_mut(&mut p.snap).vrchat.running = true;
    p.turns(2);
    p.press(Action::QuitAll);
    p.turn();
    assert_eq!(listed(&p), [Stage::Vrchat, Stage::SteamVr]);
}
