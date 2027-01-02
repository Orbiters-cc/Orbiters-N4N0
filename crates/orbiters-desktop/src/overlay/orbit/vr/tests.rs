#[allow(unused_imports)]
use super::*;

#[test]
fn hidden_or_rejected_sheet_cannot_own_a_trigger_even_beside_live_tiles() {
    use super::{Sent, Zone};
    let mut sent = Sent::default();
    let back = sent.to(Zone::SheetBack, 7);
    back.shown.0 = Some(true);
    back.alpha.0 = Some(1.);
    back.width.0 = Some(0.4);
    back.transform.0 = Some(Default::default());
    assert!(sent.accepts_input(Zone::Takeover));
    sent.to(Zone::WingAll, 8).shown.0 = Some(true);
    sent.to(Zone::SheetBack, 7).alpha.0 = Some(0.);
    assert!(!sent.accepts_input(Zone::Takeover));
    sent.to(Zone::SheetBack, 7).alpha.0 = Some(1.);
    sent.to(Zone::SheetBack, 7).shown.0 = None;
    assert!(!sent.accepts_input(Zone::Takeover));
    sent.to(Zone::SheetBack, 7).shown.0 = Some(false);
    assert!(!sent.accepts_input(Zone::SheetBack));
}

/// Review of nightly.64, R7: the usage records say a part of ours was drawn or is up only where SteamVR took it. A hand-over with no overlay (all
/// slots taken) or one SteamVR refused counts nothing; VRChat's own menu up with nothing of ours is not "our panels up"; a show SteamVR refused
/// is not up either.
#[test]
fn the_records_count_what_steamvr_took_alone() {
    use super::{count_handed, ours_up, Sent, Zone};
    let mut handed = std::collections::HashMap::new();
    count_handed(&mut handed, Zone::SheetBack, false);
    count_handed(&mut handed, Zone::Takeover, false);
    assert!(handed.is_empty(), "nothing reached SteamVR: {handed:?}");
    count_handed(&mut handed, Zone::SheetBack, true);
    assert_eq!(handed.get(&Zone::SheetBack), Some(&1));
    let mut sent = Sent::default();
    assert!(!ours_up(&sent), "nothing of ours told: VRChat's menu alone");
    sent.to(Zone::SheetBack, 7).shown.send(true, |_| Err::<(), i32>(10));
    assert!(!ours_up(&sent), "a show SteamVR refused");
    sent.to(Zone::SheetBack, 7).shown.send(true, |_| Ok::<(), i32>(()));
    assert!(ours_up(&sent), "a show SteamVR took");
    sent.to(Zone::SheetBack, 7).shown.send(false, |_| Ok::<(), i32>(()));
    assert!(!ours_up(&sent), "hidden again");
}

/// Review of 2b8b3f69: on the hand-mounted Quick Menu a sheet out of a tile was told to SteamVR at its full size's place, on the old spring, with a
/// shrunk width, and its page's laser target scaled about another point than the picture holding the page's rows. Every part of the sheet is one
/// rectangle a turn, grown about the tile pressed, and the hand's quad and the room's are made from it: the page keeps its place on its back all the way.
#[test]
fn a_sheet_out_of_a_tile_is_one_rectangle_in_the_room_and_on_a_hand() {
    use super::{clear_of_sheet_at, lies_now, Plane, Zone};
    use crate::overlay::orbit::zones;
    let (back, page) = (zones::in_units(Zone::SheetBack), zones::in_units(Zone::Takeover));
    let tile = egui::pos2(-430.0, 70.0);
    let mut appear = crate::overlay::orbit::Appear::out_of(tile, back.rect.center());
    appear.step(0.022);
    let (_, size) = appear.morph().expect("on its way");
    assert!(size > crate::overlay::orbit::MORPH_FROM && size < 0.999, "between the tile and its place: {size}");
    // A spring's way out that a part of a morphing sheet must not take.
    let outward = -17.0;
    let near = |a: egui::Vec2, b: egui::Vec2| (a - b).length() < 1e-3;
    let mut grown = Vec::new();
    for part in [back, page] {
        let rest = clear_of_sheet_at(part, true, 1.0);
        let (lies, depth) = lies_now(part, &appear, outward, true, 1.0, false);
        assert_eq!(depth, 0.0, "{:?}: nothing of the old spring", part.zone);
        assert!(near(lies.rect.min - tile, (rest.rect.min - tile) * size) && near(lies.rect.max - tile, (rest.rect.max - tile) * size), "{:?}: every point as far from the tile as its size says", part.zone);
        grown.push((rest, lies));
    }
    let ((back_rest, back_now), (page_rest, page_now)) = (grown[0], grown[1]);
    assert!(near(page_now.rect.min - back_now.rect.min, (page_rest.rect.min - back_rest.rect.min) * size), "the page lies on its rows of the back's picture");
    // The room's plane and a hand's give the same quad of it, each in its own frame: its middle where the rectangle's is, its width the rectangle's.
    let mut frame = super::Matrix34::IDENTITY;
    frame.m[0][3] = 0.3;
    for plane in [Plane { frame: super::Matrix34::IDENTITY, unit: 0.001 }, Plane { frame, unit: 0.0012 }] {
        let (b, p) = (plane.quad(&back_now, 0.0, 0.0), plane.quad(&page_now, 0.0, 0.0));
        let between = [p.transform.m[0][3] - b.transform.m[0][3], p.transform.m[1][3] - b.transform.m[1][3]];
        let wanted = (page_now.rect.center() - back_now.rect.center()) * plane.unit;
        assert!((between[0] - wanted.x).abs() < 1e-6 && (between[1] + wanted.y).abs() < 1e-6, "{between:?} against {wanted:?}");
        assert!((p.width / b.width - page_rest.rect.width() / back_rest.rect.width()).abs() < 1e-5, "both as much smaller");
    }
    // In a plane of its own it grows about its own middle; at rest it is where it rests, on its spring's last step.
    let (own, _) = lies_now(back, &appear, outward, true, 1.0, true);
    assert!(near(own.rect.center() - egui::Pos2::ZERO, back_rest.rect.center() - egui::Pos2::ZERO));
    let rested = crate::overlay::orbit::Appear::new(0, false);
    assert_eq!(lies_now(page, &rested, 0.0, true, 1.0, false), (page_rest, 0.0));
    let side = zones::in_units(Zone::WING[0]);
    assert_eq!(lies_now(side, &appear, outward, true, 1.0, false), (clear_of_sheet_at(side, true, 1.0), -outward), "a side tile is no part of it");
}

#[test]
fn camera_reposition_keeps_a_confirmed_panel_from_the_outline_and_learnt_offset() {
    use super::super::camera_reckon::Resync;
    use super::{Duration, Instant, Measuring};
    let opened = Instant::now();
    let later = opened + Duration::from_secs(8);
    let mut opening = Measuring { opened: Some(opened), ..Measuring::default() };
    let mut sync = Resync::default();
    let offset = [0.008, 0.0, 0.001];
    assert!(opening.reads_outline(later, false, sync.on_marks()));
    assert!(sync.apply_learnt_offset(offset, false));
    sync.repositioned();
    assert!(!opening.reads_outline(later, false, sync.on_marks()));
    assert!(!sync.apply_learnt_offset(offset, false));
    opening.by_person = true;
    assert!(opening.reads_outline(later, false, sync.on_marks()));
    assert!(!sync.apply_learnt_offset(offset, true));
    assert!(!opening.reads_outline(later, true, sync.on_marks()));
    assert!(!opening.reads_outline(opened, false, sync.on_marks()));
}

/// Batch 1207's cause: the camera's translations are placed on the pose the camera tools publish ([`super::CAMERA_PANEL`]); the
/// default placement (the reckoning) never published it, so the labels hid for good ("no fresh camera panel pose"). Both
/// placements publish through one function: the pose as laid, and the viewfinder's picture (410 glyph units wide, 16:9).
#[test]
fn the_camera_tools_publish_where_the_picture_is() {
    let unit = 0.001;
    let size = super::camera_picture_size(unit);
    assert!((size[0] - 0.41).abs() < 1e-6, "{size:?}");
    assert!((size[1] / size[0] - 9.0 / 16.0).abs() < 1e-6, "16:9, as VRChat's stream: {size:?}");
    let mut frame = super::Matrix34::IDENTITY;
    frame.m[0][3] = 0.37;
    frame.m[1][3] = 1.21;
    super::publish_camera_panel(&frame, unit);
    let got = *orbiters_core::locks::Locked::locked(&super::CAMERA_PANEL);
    let (at, _, published) = got.expect("published");
    assert!(at.elapsed() < std::time::Duration::from_secs(5), "fresh");
    assert_eq!(published, size);
}

/// Batch 1201 C (Enzo: "I've let the quick menu open for a while and suddenly the quick menu overlay disappeared"; his report of 13:27 showed the parts let
/// go by IDLE_OPEN with All tools up): the Quick Menu left alone is looked for every 10 s instead of let go at 60 s, and goes untouched and unconfirmed only
/// after IDLE_UNSEEN; a wheel still goes at IDLE_OPEN.
#[test]
fn a_quick_menu_left_open_is_looked_at_rather_than_let_go() {
    use super::{idle_step, IdleStep, IDLE_LOOK_EVERY, IDLE_OPEN, IDLE_UNSEEN};
    use std::time::Duration;
    let s = Duration::from_secs;
    assert_eq!(idle_step(s(59), true, None), IdleStep::Stay);
    assert_eq!(idle_step(IDLE_OPEN, true, None), IdleStep::Look);
    assert_eq!(idle_step(s(65), true, Some(s(5))), IdleStep::Stay, "a look not long ago");
    assert_eq!(idle_step(s(75), true, Some(IDLE_LOOK_EVERY)), IdleStep::Look);
    assert_eq!(idle_step(s(299), true, Some(s(10))), IdleStep::Look, "still looked for, not let go");
    assert_eq!(idle_step(IDLE_UNSEEN, true, Some(s(1))), IdleStep::LetGo);
    assert_eq!(idle_step(IDLE_OPEN, false, None), IdleStep::LetGo, "a wheel goes as before");
    assert_eq!(idle_step(s(30), false, None), IdleStep::Stay);
}

/// OVL2-1: both lasers on our parts, the right the pointer with nothing held: the left's pull takes the pointer and is the
/// press delivered; with the right's trigger held, the left takes nothing.
#[test]
fn the_other_hand_s_press_is_not_lost() {
    use super::pointer_hand;
    let both = [true, true];
    assert_eq!(pointer_hand(Some(1), both, [true, false], [false, false], [true, true]), (Some(0), None), "the left's pull: its press");
    assert_eq!(pointer_hand(Some(1), both, [true, true], [false, true], [true, true]), (Some(1), None), "the right mid-press keeps it");
    assert_eq!(pointer_hand(Some(1), both, [true, false], [false, true], [true, true]), (Some(0), Some(1)), "the right let go the same turn: its up first");
    assert_eq!(pointer_hand(Some(1), both, [true, false], [false, false], [false, true]), (Some(1), None), "a pull not begun blocked is VRChat's");
    assert_eq!(pointer_hand(Some(1), [false, true], [true, false], [false, false], [true, true]), (Some(1), None), "the left off our parts");
}

/// OVERLAY-25: right presses on a slider, both lasers leave every part while it is held, the right lets go there while
/// the left points at a part: exactly one release, delivered before the left takes the pointer; coming back without a
/// press releases nothing more.
#[test]
fn a_release_off_every_part_is_delivered_once_before_the_other_hand_points() {
    use super::pointer_hand;
    // (laser on a part [left, right], triggers [left, right])
    let turns = [
        ([false, true], [false, false]),
        ([false, true], [false, true]),  // the right presses on the slider
        ([false, false], [false, true]), // both off every part, the right still held
        ([true, false], [false, false]), // the right lets go off every part, the left points
        ([true, true], [false, false]),  // back, no press
        ([true, true], [false, false]),
    ];
    let (mut active, mut was, mut releases, mut pointers) = (None, [false; 2], 0, Vec::new());
    for (on, triggers) in turns {
        let (now, let_go) = pointer_hand(active, on, triggers, was, [false; 2]);
        if let_go.is_some() {
            releases += 1;
        }
        active = now;
        // As the turn does after it: the pointer's own up, unless delivered above.
        if let Some(h) = active {
            if !triggers[h] && was[h] && let_go.is_none() {
                releases += 1;
            }
        }
        pointers.push(active);
        was = triggers;
    }
    assert_eq!(releases, 1);
    assert_eq!(pointers, [Some(1), Some(1), Some(1), Some(0), Some(0), Some(0)], "the left keeps the pointer it took");
    // A hand still held off every part stays the pointer; one that points keeps it as before.
    assert_eq!(pointer_hand(Some(1), [true, false], [false, true], [false, true], [false; 2]), (Some(1), None));
    assert_eq!(pointer_hand(Some(0), [true, true], [false, false], [false, false], [false; 2]), (Some(0), None));
    assert_eq!(pointer_hand(None, [true, true], [false, false], [false, false], [false; 2]), (Some(1), None));
    assert_eq!(pointer_hand(Some(0), [false, false], [false, false], [false, false], [false; 2]), (None, None), "no press, nothing to let go");
}

/// verify2: a sheet picture SteamVR did not take keeps its damage for the next turn, and the sheet takes no press until a picture
/// is shown; the tiles beside it stay pressable.
#[test]
fn an_unshown_sheet_keeps_its_damage_and_takes_no_press() {
    use super::{sheet_pressable, sheet_unshown_after, Zone};
    let mut pending = None;
    assert!(sheet_unshown_after(false, [10, 10, 50, 50], &mut pending));
    assert_eq!(pending, Some([10, 10, 50, 50]));
    assert!(sheet_unshown_after(false, [0, 20, 30, 80], &mut pending));
    assert_eq!(pending, Some([0, 10, 50, 80]), "both kept");
    assert!(!sheet_pressable(Zone::Takeover, true) && !sheet_pressable(Zone::SheetBack, true));
    assert!(sheet_pressable(Zone::WingWorlds, true), "the side tiles stay pressable");
    let mut pending = None;
    assert!(!sheet_unshown_after(true, [0, 0, 1, 1], &mut pending));
    assert_eq!(pending, None);
    assert!(sheet_pressable(Zone::Takeover, false));
}

/// REL-2: the panels as they were at the top of the turn (nine wing parts, the "len is 9" of the panic) and a press that
/// opened the Worlds sheet since: no small place this turn, no panic; with the page in the snapshot, the place as before.
#[test]
fn a_sheet_opened_by_a_press_this_turn_is_not_indexed_past_the_snapshot() {
    use super::{placed_at, small_place_in, Placing, Quad, Zone};
    use crate::overlay::orbit::zones::Placed;
    let part = |zone| {
        let quad = Quad { transform: super::Matrix34::IDENTITY, width: 1.0, height: 0.5625 };
        (quad, Placed { zone, rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0)), center: egui::pos2(0.0, 0.0), unit: 1.0 })
    };
    let wing = [
        Zone::WingYouTube, Zone::WingWorlds, Zone::WingInstances, Zone::WingName, Zone::WingAll, Zone::QmCaption, Zone::WingTalk, Zone::WingPictures,
        Zone::WingPlaying,
    ];
    let quads: Vec<_> = wing.iter().map(|z| part(*z)).collect();
    let placing = vec![Placing::Room; quads.len()];
    let hole = egui::Rect::from_min_size(egui::pos2(312.0, 88.0), egui::vec2(400.0, 400.0));
    // The parts of now: the sheet's back and page added by the press.
    let now: Vec<Zone> = wing.iter().copied().chain([Zone::SheetBack, Zone::Takeover]).collect();
    assert_eq!(now.iter().position(|z| *z == Zone::Takeover), Some(10), "what the old code indexed `quads` with");
    assert_eq!(small_place_in(&wing, &quads, &placing, hole), None);
    assert!(placed_at(&quads, &placing, 9).is_none() && placed_at(&quads, &placing, usize::MAX).is_none());
    // Next turn: the snapshot has the page.
    let quads: Vec<_> = now.iter().map(|z| part(*z)).collect();
    let mut placing = vec![Placing::Room; quads.len()];
    let (at, radius) = small_place_in(&now, &quads, &placing, hole).expect("the page is in the snapshot");
    assert_eq!(at.m[0][3], 0.0, "the hole's centre is the page's");
    assert!(radius > 0.0);
    let mut moved = super::Matrix34::IDENTITY;
    moved.m[1][3] = 2.0;
    placing[10] = Placing::At(moved);
    assert_eq!(small_place_in(&now, &quads, &placing, hole).unwrap().0.m[1][3], 2.0, "where the page is placed");
}

/// LIGHT-VR-5: a part's width and alpha are told to SteamVR at their smallest change, compared bit for bit, each on its own
/// (told once, an overlay made anew, a refused call: `resting_parts_tell_steamvr_nothing`).
#[test]
fn unchanged_overlay_properties_are_not_told_again() {
    use super::{Sent, Zone};
    let mut sent = Sent::default();
    let mut told = |alpha: f32| {
        let part = sent.to(Zone::WingWorlds, 7);
        (part.width.send(0.2, |_| Ok::<(), i32>(())), part.alpha.send(alpha, |_| Ok::<(), i32>(())))
    };
    assert_eq!([1.0, 1.0, 1.000_001, -0.0, 0.0, 0.0].map(&mut told), [(true, true), (false, false), (false, true), (false, true), (false, true), (false, false)]);
}

/// DOV-27: at rest SteamVR is told nothing of the parts: not whether they show (it was asked back for every part and every
/// overlay not up, each turn), not the place they keep, not to hide again what is hidden. What changes is told once; a refused
/// show and an overlay made anew are told again; closing hides what is up, once.
#[test]
fn resting_parts_tell_steamvr_nothing() {
    use super::{tell_parts, Sent, Tell, Wanted, Zone};
    use std::cell::{Cell, RefCell};
    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<(&'static str, u64)>>,
        refuse_show: Cell<bool>,
    }
    impl Tell for Recorder {
        fn show(&self, h: u64) -> Result<(), i32> {
            self.calls.borrow_mut().push(("show", h));
            if self.refuse_show.get() { Err(1) } else { Ok(()) }
        }
        fn hide(&self, h: u64) -> Result<(), i32> {
            self.calls.borrow_mut().push(("hide", h));
            Ok(())
        }
        fn width(&self, h: u64, _: f32) -> Result<(), i32> {
            self.calls.borrow_mut().push(("width", h));
            Ok(())
        }
        fn transform(&self, h: u64, _: &super::Matrix34) -> Result<(), i32> {
            self.calls.borrow_mut().push(("transform", h));
            Ok(())
        }
        fn alpha(&self, h: u64, _: f32) -> Result<(), i32> {
            self.calls.borrow_mut().push(("alpha", h));
            Ok(())
        }
    }
    let at = |x: f32| {
        let mut m = super::Matrix34::IDENTITY;
        m.m[0][3] = x;
        m
    };
    let up = [Zone::WingWorlds, Zone::WingAll, Zone::QmCaption, Zone::SheetBack];
    // Parts up, and three overlays of parts that were up once (the wheel's, the camera's) and are not now.
    let mut handles: HashMap<Zone, u64> = up.iter().copied().zip(1..).collect();
    handles.extend([(Zone::WheelWorlds, 5), (Zone::WheelAll, 6), (Zone::CameraQr, 7)]);
    let wanted = |i: usize, x: f32| Wanted::Shown { width: 0.1 + i as f32 / 100.0, transform: at(x + i as f32), alpha: 1.0 };
    fn told(tell: &Recorder, sent: &mut Sent, handles: &HashMap<Zone, u64>, parts: Vec<(Zone, Wanted)>) -> (Vec<(&'static str, u64)>, Vec<Zone>) {
        let shown = tell_parts(tell, sent, handles, parts.into_iter());
        (std::mem::take(&mut *tell.calls.borrow_mut()), shown)
    }
    let (tell, mut sent) = (Recorder::default(), Sent::default());
    macro_rules! turn {
        ($parts:expr) => {
            told(&tell, &mut sent, &handles, $parts)
        };
    }
    let resting = || up.iter().enumerate().map(|(i, z)| (*z, wanted(i, 0.0))).collect::<Vec<_>>();
    // The menu opens: each part up is told everything and shown, each other overlay hidden. Then a hundred turns at rest.
    let (opening, shown) = turn!(resting());
    let mut at_rest = 0;
    for _ in 0..100 {
        let (calls, shown) = turn!(resting());
        at_rest += calls.len();
        assert!(shown.is_empty());
    }
    println!("SteamVR calls with {} parts up and 3 other overlays: {} as the menu opens, {at_rest} in 100 turns at rest", up.len(), opening.len());
    assert_eq!(at_rest, 0, "calls in 100 resting turns");
    assert_eq!(opening.len(), up.len() * 4 + 3, "{opening:?}");
    assert_eq!(shown, up);
    // The hand moves one part: its place alone.
    let mut moved = resting();
    moved[1].1 = wanted(1, 0.5);
    assert_eq!(turn!(moved.clone()).0, [("transform", 2)]);
    assert!(turn!(moved.clone()).0.is_empty());
    // A part not up any more (no picture yet, or faded away) is hidden once, and stays so with nothing told.
    moved[2].1 = Wanted::Hidden;
    assert_eq!(turn!(moved.clone()).0, [("hide", 3)]);
    for _ in 0..10 {
        assert!(turn!(moved.clone()).0.is_empty());
    }
    // Up again where it was: shown, nothing else (SteamVR kept its width, place and alpha).
    let (calls, shown) = turn!(resting());
    assert_eq!((calls, shown), (vec![("transform", 2), ("show", 3)], vec![Zone::QmCaption]));
    // Closed: what is up is hidden once; turn after turn with nothing up tells nothing.
    let (mut calls, _) = turn!(Vec::new());
    let closed: usize = (0..100).map(|_| turn!(Vec::new()).0.len()).sum();
    println!("closing: {} calls, then {closed} in 100 turns closed", calls.len());
    calls.sort();
    assert_eq!(calls, [("hide", 1), ("hide", 2), ("hide", 3), ("hide", 4)]);
    assert_eq!(closed, 0);
    // A show SteamVR refused is told again next turn, until it takes.
    tell.refuse_show.set(true);
    let one = vec![(Zone::WingWorlds, wanted(0, 0.0))];
    assert_eq!(turn!(one.clone()).0, [("show", 1)]);
    assert_eq!(turn!(one.clone()).0, [("show", 1)]);
    tell.refuse_show.set(false);
    assert_eq!(turn!(one.clone()).0, [("show", 1)]);
    assert!(turn!(one.clone()).0.is_empty());
    // An overlay given back and made again (or another handle for the part) is told everything.
    sent.forget(1);
    assert_eq!(turn!(one.clone()).0.len(), 4);
    handles.insert(Zone::WingWorlds, 9);
    assert_eq!(turn!(one).0, [("width", 9), ("transform", 9), ("alpha", 9), ("show", 9)]);
}

#[test]
fn camera_takeover_preserves_held_and_independent_views() {
    let mut turn=super::Turn::default();
    let mut borrowed=true;
    super::camera_takeover_view(&mut turn,&mut borrowed,false);
    assert!(!borrowed);
    assert!(matches!(turn.worlds.as_slice(),[super::super::super::worlds::Relayed::View(super::super::super::worlds::panel::Action::Hide)]));
    let mut turn=super::Turn::default();
    let mut borrowed=true;
    super::camera_takeover_view(&mut turn,&mut borrowed,true);
    assert!(turn.worlds.is_empty() && !borrowed);
    super::camera_takeover_view(&mut turn,&mut borrowed,false);
    assert!(turn.worlds.is_empty(), "taking the view gave it independent ownership");
}
use super::*;
use orbiters_core::settings::OrbitSettings;

/// Enzo, 2026-11-14: the 3D view found SteamVR's 128 overlay slots taken. A part refused is asked for again (it was kept as 0 for good,
/// never to show), and the parts not up give their slots back for the view, to be made again, whole, when they next show.
#[test]
fn parts_give_their_slots_back_and_a_refused_part_is_made_once_there_is_room() {
    use crate::overlay::slots::fake::{Process, World, ALL};
    use crate::overlay::slots::Slots as _;
    let world = std::cell::RefCell::new(World::default());
    let (others, us) = (Process { world: &world, id: 1 }, Process { world: &world, id: 2 });
    let (mut handles, mut refused) = (HashMap::new(), HashMap::new());
    let t0 = Instant::now();
    let key = "cc.orbiters.desktop.orbit";
    // The wheel and the camera's tiles were up once; Enzo is on a page now.
    let wheel = [Zone::WheelWorlds, Zone::WheelAll, Zone::WheelCaption, Zone::CameraQr, Zone::CameraRecord];
    for zone in wheel.into_iter().chain([Zone::WingWorlds, Zone::SheetBack]) {
        assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Ok((_, true))));
    }
    let taken = world.borrow().overlays.len();
    others.take(ALL - taken);
    // No room: refused, not kept, not asked again at once, asked again a moment later.
    assert_eq!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0), Err(Some(crate::overlay::slots::LIMIT_EXCEEDED)));
    assert!(!handles.contains_key(&Zone::WheelPictures));
    assert_eq!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0 + Duration::from_millis(100)), Err(None));
    // The view needs room: what is not up goes back, what is up stays.
    let gone = hidden_parts(&mut handles, &[Zone::WingWorlds, Zone::SheetBack], |_| false);
    for h in &gone {
        us.destroy(*h).unwrap();
    }
    assert_eq!(gone.len(), wheel.len());
    assert_eq!(world.borrow().free(), wheel.len());
    assert!(handles.contains_key(&Zone::WingWorlds) && handles.contains_key(&Zone::SheetBack));
    // A part seen is never taken away, up or not.
    let seen = *handles.get(&Zone::WingWorlds).unwrap();
    assert!(hidden_parts(&mut handles, &[], |h| h == seen).iter().all(|h| *h != seen));
    // The refused one comes once room is there and its moment passed; one given back is made again (no key left in use).
    assert!(matches!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0 + REFUSED_WAITS), Ok((_, true))));
    assert!(matches!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelWorlds, t0 + REFUSED_WAITS), Ok((_, true))));
}

/// Enzo, 2026-12-03 (0.3.13-dev.65, his headset): the camera's tools never showed, the pointer stopping on buttons that were not there,
/// until N4N0 was restarted: SteamVR's slots were all taken (error 13 ×372 in his log) while the wheel's and the Quick Menu's parts kept
/// theirs, hidden. Now a part refused for want of room makes room at once and shows the next turn, without a restart; and until it has
/// an overlay no laser stops on it.
#[test]
fn the_camera_s_tools_show_when_slots_run_out_and_are_never_pressed_unseen() {
    use crate::overlay::slots::fake::{Process, World, ALL};
    use crate::overlay::slots::Slots as _;
    let world = std::cell::RefCell::new(World::default());
    let (others, us) = (Process { world: &world, id: 1 }, Process { world: &world, id: 2 });
    let (mut handles, mut refused) = (HashMap::new(), HashMap::new());
    let t0 = Instant::now();
    let key = "cc.orbiters.desktop.orbit";
    // The wheel, its bloom and the Quick Menu's tiles were up earlier; other programs took the rest.
    let earlier = [Zone::WheelWorlds, Zone::WheelAll, Zone::WheelCaption, Zone::WingWorlds];
    for zone in earlier {
        assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Ok((_, true))));
    }
    let taken = world.borrow().overlays.len();
    others.take(ALL - taken);
    // The camera opens: its tiles are refused, and are seen nowhere (a laser passes through).
    let camera = [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraQr];
    for zone in camera {
        assert_eq!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Err(Some(crate::overlay::slots::LIMIT_EXCEEDED)));
        assert!(!has_overlay(&handles, zone));
        let quad = Quad { transform: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, -0.5]] }, width: 0.1, height: 0.1 };
        assert_eq!(seen_at(quad, &Placing::Room, has_overlay(&handles, zone)).width, 0.0);
    }
    // Room is made from the hidden parts at once; the same turn's refusal does not hold the camera's tiles back a second.
    let gone = make_room(&mut handles, &mut refused, &camera, |_| false);
    for h in &gone {
        us.destroy(*h).unwrap();
    }
    assert_eq!(gone.len(), earlier.len());
    for zone in camera {
        assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0 + Duration::from_millis(11)), Ok((_, true))), "{zone:?}");
        assert!(has_overlay(&handles, zone));
    }
    // A page shows on its sheet's back.
    assert!(!has_overlay(&handles, Zone::Takeover));
    handles.insert(Zone::SheetBack, 99);
    assert!(has_overlay(&handles, Zone::Takeover));
}

/// Round 5's judges: the wing's tiles ran into a sheet's right edge. It moves away, and only with a sheet up.
#[test]
fn a_wing_stands_off_a_sheet_and_only_a_wing() {
    let place = |zone, x: f32| Placed { zone, rect: egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(80.0, 80.0)), center: egui::Pos2::ZERO, unit: 1.0 };
    let right = place(Zone::WingWorlds, 400.0);
    let (with, without) = (clear_of_sheet(right, true).rect.left(), clear_of_sheet(right, false).rect.left());
    assert!(with > without && without >= 400.0 + 6.0, "at least a tile's gap: {with} {without}");
    assert!(clear_of_sheet(place(Zone::WingWorlds, -480.0), true).rect.left() < -480.0);
    let sheet = place(Zone::Takeover, 0.0);
    assert_eq!(clear_of_sheet(sheet, true).rect.left(), sheet.rect.left());
    assert!(clear_of_sheet(sheet, true).rect.top() < sheet.rect.top(), "clear of VRChat's tab row");
}

/// OWNER DECISION (Enzo, repeatedly; latest 2026-11-13): the Quick Menu's side tiles stay while a page is open. Where a headset has them then, on either hand's
/// side and in the strip, each is clear of the page and its head, and of the other tiles. Do not remove: see AGENTS.md, "Owner decisions".
#[test]
fn the_page_grows_from_its_foot_and_the_side_tiles_stay_beside_it_at_every_size() {
    use orbiters_core::settings::OrbitSettings;
    for page in OrbitSettings::PAGE_SIZES_VR {
        let laid = [Zone::SheetBack, Zone::Takeover].map(|z| clear_of_sheet_at(sheet_place_at(z, page), true, page).rect);
        let (back, take) = (laid[0], laid[1]);
        // The same shape at every size: what is painted on it is the same picture, only larger or smaller.
        let plain = sheet_place(Zone::Takeover).rect;
        assert!((take.aspect_ratio() - plain.aspect_ratio()).abs() < 1e-3, "{page}");
        assert!((take.width() / plain.width() - page).abs() < 1e-3, "{page}");
        // Its foot stays where it is (never further over VRChat's tab row), its head on top of it.
        assert!((take.bottom() - clear_of_sheet(sheet_place(Zone::Takeover), true).rect.bottom()).abs() < 1e-3, "{page}");
        // Its backing and head round it as at today's size, only scaled.
        let plain_back = clear_of_sheet(sheet_place(Zone::SheetBack), true).rect;
        let plain_take = clear_of_sheet(sheet_place(Zone::Takeover), true).rect;
        assert!(((back.top() - take.top()) - (plain_back.top() - plain_take.top()) * page).abs() < 1e-2 && back.contains_rect(take), "{page}: {back:?} {take:?}");
        // The side tiles beside it, whole, never under it.
        for hand in 0..2 {
            for p in quick_menu_places(hand).into_iter().filter(|p| Zone::WING.contains(&p.zone)) {
                let at = clear_of_sheet_at(p, true, page).rect;
                assert!(!at.intersects(take) && !at.intersects(back), "{page} {:?}: {at:?} on {take:?}", p.zone);
            }
        }
    }
}

#[test]
fn side_tiles_stay_beside_a_page() {
    let page = [Zone::SheetBack, Zone::Takeover].map(|z| clear_of_sheet(sheet_place(z), true).rect);
    for (layout, places) in [("right hand", quick_menu_places(0)), ("left hand", quick_menu_places(1)), ("strip", strip_places())] {
        let laid: Vec<Placed> = places.iter().map(|p| clear_of_sheet(*p, true)).collect();
        if layout != "strip" {
            assert!(Zone::WING.iter().all(|z| laid.iter().any(|p| p.zone == *z)), "{layout}: the whole wing");
        }
        for a in &laid {
            assert!(page.iter().all(|r| !r.intersects(a.rect)), "{layout}: {:?} {:?} over the page {page:?}", a.zone, a.rect);
        }
    }
}

fn at(t0: Instant, ms: u64) -> Instant {
    t0 + Duration::from_millis(ms)
}

/// Runs presses (hand, from, to) in ms and says what is open at the end.
fn run(buttons: &mut MenuButtons, t0: Instant, presses: &[(usize, u64, u64)], until: u64) -> Open {
    let mut open = buttons.open();
    for ms in (0..=until).step_by(11) {
        let down = std::array::from_fn(|hand| presses.iter().any(|&(h, a, b)| h == hand && (a..b).contains(&ms)));
        open = buttons.step(down, at(t0, ms));
    }
    open
}

/// [`run`] from `from` ms on, so that a press under way at `from` goes on.
fn run_span(buttons: &mut MenuButtons, t0: Instant, presses: &[(usize, u64, u64)], from: u64, until: u64) -> Open {
    let mut open = buttons.open();
    for ms in (from..=until).step_by(11) {
        let down = std::array::from_fn(|hand| presses.iter().any(|&(h, a, b)| h == hand && (a..b).contains(&ms)));
        open = buttons.step(down, at(t0, ms));
    }
    open
}

fn fresh(t0: Instant) -> MenuButtons {
    let mut b = MenuButtons::default();
    b.step([false; 2], t0);
    b
}

#[test]
fn a_short_press_is_the_quick_menu_and_a_long_one_the_wheel_on_that_hand() {
    let t0 = Instant::now();
    assert_eq!(run(&mut fresh(t0), t0, &[(1, 100, 250)], 400), Open::QuickMenu(1), "on the hand that opened it");
    assert_eq!(run(&mut fresh(t0), t0, &[(0, 100, 250)], 400), Open::QuickMenu(0));
    assert_eq!(run(&mut fresh(t0), t0, &[(0, 100, 900)], 700), Open::Wheel(0), "while still held");
    assert_eq!(run(&mut fresh(t0), t0, &[(1, 100, 900)], 1000), Open::Wheel(1), "and after it");
}

/// What Enzo saw: the Quick Menu's parts going when it opened and coming when it closed.
#[test]
fn opening_the_other_menu_takes_the_first_s_place_and_never_turns_it_inside_out() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    // A held press of the other hand over the Quick Menu: VRChat does nothing at all (sandbox, 2026-11-30), and neither do these; its own hand's
    // short press closes it.
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    assert_eq!(run(&mut b, t0, &[(0, 400, 1100)], 1200), Open::QuickMenu(1));
    assert_eq!(run(&mut b, t0, &[(1, 1300, 1400)], 1500), Open::Closed);
    // Then the Quick Menu opens with its first press, and closes with its second.
    assert_eq!(run(&mut b, t0, &[(1, 1600, 1700)], 1800), Open::QuickMenu(1));
    assert_eq!(run(&mut b, t0, &[(1, 1900, 2000)], 2100), Open::Closed);
    // A tap with a wheel open closes it on its own hand (Enzo), and it takes another for the Quick Menu; on the other hand, it closes the wheel and opens
    // the Quick Menu on that hand at once (sandbox, 2026-11-30: shots/L/campaign/sheet-35-otherhand-wheel).
    assert_eq!(run(&mut b, t0, &[(0, 2200, 2900)], 3000), Open::Wheel(0));
    assert_eq!(run(&mut b, t0, &[(0, 3100, 3200)], 3300), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(0, 3310, 3390)], 3400), Open::QuickMenu(0));
    assert_eq!(run(&mut b, t0, &[(0, 3405, 3480)], 3490), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(0, 3800, 4500)], 4600), Open::Wheel(0), "then a hold: the wheel");
    assert_eq!(run(&mut b, t0, &[(1, 4700, 4800)], 4900), Open::QuickMenu(1), "the other hand's tap: the Quick Menu there");
    assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::Closed);
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 3310, 3390)], 3400), Open::QuickMenu(1));
    // Enzo: a Quick Menu opened on the other hand closes the first, and is the one open: the next press there closes it.
    assert_eq!(run(&mut b, t0, &[(0, 3400, 3500)], 3600), Open::QuickMenu(0));
    assert_eq!(run(&mut b, t0, &[(1, 3700, 3800)], 3900), Open::QuickMenu(1));
    assert_eq!(run(&mut b, t0, &[(1, 4000, 4100)], 4200), Open::Closed);
    // A wheel on the other hand takes the place of the first.
    assert_eq!(run(&mut b, t0, &[(0, 4300, 5000)], 5100), Open::Wheel(0));
    assert_eq!(run(&mut b, t0, &[(1, 5200, 5900)], 6000), Open::Wheel(1));
}

/// Enzo: walking closes VRChat's menu, and left the parts inside out.
#[test]
fn walking_closes_the_quick_menu_and_the_next_press_opens_it() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    b.walking();
    assert_eq!(b.open(), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 400, 500)], 600), Open::QuickMenu(1), "open with the next press, not inside out");
    // The wheel stays: its stick is what picks its slices.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 900)], 1000), Open::Wheel(0));
    b.walking();
    assert_eq!(b.open(), Open::Wheel(0));
}

#[test]
fn a_button_already_held_when_this_starts_presses_nothing() {
    let t0 = Instant::now();
    let mut b = MenuButtons::default();
    assert_eq!(b.step([true, false], t0), Open::Closed);
    assert_eq!(b.step([true, false], at(t0, 900)), Open::Closed);
    assert_eq!(b.step([false, false], at(t0, 950)), Open::Closed);
    assert_eq!(b.step([true, false], at(t0, 1000)), Open::Closed, "a new press");
    assert_eq!(b.step([false, false], at(t0, 1100)), Open::QuickMenu(0));
}

/// When a menu closed some way that cannot be seen, the parts' close puts it right, in one press and for good.
#[test]
fn the_close_button_says_nothing_is_open_and_the_next_press_opens() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    b.reset();
    assert_eq!(b.open(), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 400, 500)], 600), Open::QuickMenu(1), "open with the next press, not inside out");
}

fn turned(grip: &Matrix34, degrees: f32) -> Matrix34 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |v: [f32; 3]| [v[0] * cos + v[2] * sin, v[1], -v[0] * sin + v[2] * cos];
    space::from_axes(turn(space::axis(grip, 0)), turn(space::axis(grip, 1)), turn(space::axis(grip, 2)), space::position(grip))
}

fn grip() -> Matrix34 {
    space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.3, 1.2, -0.4])
}

/// VRChat's "On Hud" (a person's report, 2026-12-28: the ring stayed on the hand while the wheel was before their eyes).
#[test]
fn a_wheel_before_the_eyes_is_read_and_faces_them() {
    assert_eq!(action_menu_huds(), [None; 2], "no real registry in tests");
    let at = |v: f64| Some(v.to_le_bytes());
    let left = HUD_UNMOVED[0];
    assert_eq!(on_hud(None, [None; 2], left), None);
    assert_eq!(on_hud(Some(0), [at(4.0), at(2.0)], left), None, "off, whatever its place was");
    assert_eq!(on_hud(Some(1), [None, None], left), Some([10.0, -10.0]), "never moved");
    assert_eq!(on_hud(Some(1), [at(4.0), at(-2.5)], left), Some([4.0, -2.5]));
    assert_eq!(on_hud(Some(1), [at(f64::NAN), at(1e9)], left), Some(left));

    let tune = Tune::default();
    for place in [[0.0, 0.0], [20.0, 10.0], [-15.0, -25.0], HUD_UNMOVED[0], HUD_UNMOVED[1]] {
        let on_head = wheel_on_head(place, &tune);
        let from = space::position(&on_head);
        assert!((space::length(from) - tune.hud_distance).abs() < 1e-4);
        assert!(from[2] < 0.0, "before the eyes: {from:?}");
        let toward = space::scale(from, -1.0 / tune.hud_distance);
        assert!(space::length(space::sub(space::axis(&on_head, 2), toward)) < 1e-4, "it faces them");
        let (x, y, z) = (space::axis(&on_head, 0), space::axis(&on_head, 1), space::axis(&on_head, 2));
        assert!(space::length(space::sub(space::cross(x, y), z)) < 1e-4 && y[1] > 0.0, "upright, not mirrored");
    }
    // Where VRChat's own wheels were seen before the eyes, neither moved by the person (metres from between the eyes).
    for (place, seen) in HUD_UNMOVED.into_iter().zip([[-0.171, -0.174, -0.969], [0.171, -0.174, -0.969]]) {
        let from = space::position(&wheel_on_head(place, &tune));
        assert!(space::length(space::sub(from, seen)) < 0.01, "{from:?} for {seen:?}");
    }
    // The rim seen there at 50 and 100 %: inside every ring of ours, at every size of our controls.
    for (fraction, radius) in [(0.5, 0.157), (1.0, 0.194)] {
        for size in orbiters_core::settings::OrbitSettings::VR_SIZES {
            for ring in Zone::WHEEL.iter().filter_map(|zone| zone.ring()) {
                assert!(ring.inner * tune.hud_radius * wheel_scale(Some(fraction), size) / 100.0 > radius, "{fraction} {size}");
            }
        }
    }
}

#[test]
fn action_menu_percentage_is_per_hand_and_the_rim_clears_the_game() {
    assert_eq!(action_menu_sizes(), [None; 2], "no real registry in tests");
    for bad in [f64::NAN, f64::INFINITY, -1.0, 100.0] {
        assert_eq!(wheel_fraction(&bad.to_le_bytes()), None);
    }
    assert_eq!(wheel_fraction(&[1, 0, 0, 0]), None);
    assert_eq!(wheel_scale(None, 1.25), 1.25);
    let tune = Tune::default();
    for hand in 0..2 {
        for (fraction, radius) in [(0.5f64, 0.1018), (0.75, 0.1196), (1.0, 0.1374)] {
            let setting = wheel_fraction(&fraction.to_le_bytes());
            assert_eq!(setting, Some(fraction as f32));
            for size in orbiters_core::settings::OrbitSettings::VR_SIZES {
                let plane = wheel_plane(&grip(), hand, &tune, wheel_scale(setting, size));
                for zone in Zone::WHEEL {
                    if let Some(ring) = zone.ring() {
                        assert!(ring.inner * plane.unit > radius, "{hand} {zone:?} {fraction} {size}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_wheel_and_the_quick_menu_turn_with_the_hand_that_opened_them() {
    let tune = Tune::default();
    for plane_of in [wheel_plane as fn(&Matrix34, usize, &Tune, f32) -> Plane, quick_menu_plane] {
        let (a, b) = (plane_of(&grip(), 1, &tune, 1.0), plane_of(&turned(&grip(), 90.0), 1, &tune, 1.0));
        // Turning the hand turns the plane just as much: seen from the hand, nothing moved.
        let seen = |p: &Plane, g: &Matrix34| space::compose(&space::inverse(g), &p.frame);
        let (from_a, from_b) = (seen(&a, &grip()), seen(&b, &turned(&grip(), 90.0)));
        for i in 0..3 {
            for j in 0..4 {
                assert!((from_a.m[i][j] - from_b.m[i][j]).abs() < 0.001, "it turned with the hand");
            }
        }
        // And it stays as far from the hand, wherever the hand is.
        let distance = |p: &Plane, g: &Matrix34| space::length(space::sub(space::position(&p.frame), space::position(g)));
        assert!((distance(&a, &grip()) - distance(&b, &turned(&grip(), 90.0))).abs() < 0.001);
        // A proper frame: its axes square, its +Z what they make.
        let (x, y, z) = (space::axis(&a.frame, 0), space::axis(&a.frame, 1), space::axis(&a.frame, 2));
        assert!(space::dot(x, y).abs() < 0.01 && space::dot(y, z).abs() < 0.01);
        assert!(space::length(space::sub(space::cross(x, y), z)) < 0.01, "right-handed: not a mirror image");
    }
}

#[test]
fn a_plane_keeps_its_share_of_the_wheel_and_grip_holding_undoes_it() {
    let tune = Tune::default();
    let plane = wheel_plane(&grip(), 1, &tune, 1.0);
    let top = plane.quad(&zones::in_units(Zone::WheelWorlds), 0.0, NEAR_M);
    let up = space::dot(space::sub(space::position(&top.transform), space::position(&plane.frame)), space::axis(&plane.frame, 1));
    assert!(up > 0.0, "the first cell is toward the picture's top");
    assert!((top.width / tune.wheel_radius - zones::Zone::WheelWorlds.units().width() / 100.0).abs() < 0.01);
    let large = wheel_plane(&grip(), 1, &tune, 1.25).quad(&zones::in_units(Zone::WheelWorlds), 0.0, 0.0).width;
    assert!((large / top.width - 1.25).abs() < 0.01);
    assert!(OrbitSettings::VR_SIZES.contains(&1.25));
    let back = grip_holding(&plane.frame, &tune.wheel(1));
    assert!(space::length(space::sub(space::position(&back), space::position(&grip()))) < 0.001);
    assert!(space::dot(space::axis(&back, 1), space::axis(&grip(), 1)) > 0.999);
}

/// What is laid on one hand: exact on that hand, mirrored on the other until it has its own.
#[test]
fn a_plane_laid_on_a_hand_is_kept_and_mirrored_on_the_other() {
    let laid = space::from_axes([0.6, 0.0, 0.8], [0.0, 1.0, 0.0], [-0.8, 0.0, 0.6], [0.05, 0.1, -0.2]);
    let mut tune = Tune { wheel_on: [None; 2], ..Tune::default() };
    tune.wheel_on[1] = Some(to_saved(&laid));
    let right = tune.wheel(1);
    assert_eq!(right.m, laid.m);
    let left = tune.wheel(0);
    assert!((space::position(&left)[0] + 0.05).abs() < 0.001, "the other side of the controller");
    assert!((space::position(&left)[1] - 0.1).abs() < 0.001);
    let (x, y, z) = (space::axis(&left, 0), space::axis(&left, 1), space::axis(&left, 2));
    assert!(space::length(space::sub(space::cross(x, y), z)) < 0.001, "still not a mirror image of a picture");
    // The measured Quick Menus are nearly each other's mirror image, as they should be.
    let (qm_left, qm_right) = (Tune::default().quick_menu(0), mirrored(&Tune::default().quick_menu(1)));
    assert!(space::length(space::sub(space::position(&qm_left), space::position(&qm_right))) < 0.01);
    for axis in 0..3 {
        assert!(space::dot(space::axis(&qm_left, axis), space::axis(&qm_right, axis)) > 0.99, "{axis}");
    }
    // Its own, once it has one; and the Quick Menu is apart from all this.
    tune.wheel_on[0] = Some(to_saved(&laid));
    assert_eq!(tune.wheel(0).m, laid.m);
    assert_eq!(tune.quick_menu(1).m, Tune::default().quick_menu(1).m);
}

fn moved(m: &Matrix34, by: f32) -> Matrix34 {
    space::from_axes(space::axis(m, 0), space::axis(m, 1), space::axis(m, 2), space::add(space::position(m), [by, 0.0, 0.0]))
}

#[test]
fn a_tile_on_its_spring_trails_the_hand_goes_past_a_little_and_settles() {
    let start = grip();
    let mut tile = Jelly::at(&start);
    // At rest it stays exactly there.
    let still = tile.step(&start, 0.5, 0.0, 0.011);
    assert!(space::length(space::sub(space::position(&still), space::position(&start))) < 0.0001);
    // The hand jumps 3 cm: it trails, then passes it a little, then settles.
    let to = moved(&start, 0.03);
    let first = space::position(&tile.step(&to, 0.5, 0.0, 0.011))[0] - space::position(&start)[0];
    assert!(first > 0.0 && first < 0.03, "it trails: {first}");
    let (mut most, mut end) = (first, first);
    for _ in 0..120 {
        end = space::position(&tile.step(&to, 0.5, 0.0, 0.011))[0] - space::position(&start)[0];
        most = most.max(end);
    }
    assert!(most > 0.03, "a little bounce: {most}");
    assert!(most < 0.042, "a little: {most}");
    assert!((end - 0.03).abs() < 0.0005, "settled: {end}");
}

#[test]
fn a_hand_flung_about_does_not_leave_a_tile_behind_and_far_tiles_are_looser() {
    let start = grip();
    let (mut firm, mut loose) = (Jelly::at(&start), Jelly::at(&start));
    let to = moved(&start, 2.0);
    let trail = |at: &Matrix34| space::length(space::sub(space::position(at), space::position(&to)));
    let (mut a, mut b) = (0.0, 0.0);
    for _ in 0..3 {
        a = trail(&firm.step(&to, 0.0, 0.0, 0.011));
        b = trail(&loose.step(&to, 1.0, 0.0, 0.011));
    }
    assert!(a <= JELLY_REACH_M + 0.0001 && b <= JELLY_REACH_M + 0.0001, "{a} {b}");
    // A hand's small move, to see the difference within reach.
    let near = moved(&start, 0.02);
    let (mut firm, mut loose) = (Jelly::at(&start), Jelly::at(&start));
    let (x, y) = (space::position(&firm.step(&near, 0.0, 0.0, 0.02))[0], space::position(&loose.step(&near, 1.0, 0.0, 0.02))[0]);
    assert!(x > y, "{x} {y}");
}

/// Enzo: "the vrchat one might actually have some smoothing to it".
#[test]
fn a_rigid_part_follows_the_hand_softly_and_a_shake_is_no_jitter() {
    let start = grip();
    // No smoothing: where the hand is.
    let mut none = Smooth::at(&start);
    let to = moved(&start, 0.03);
    assert!(space::length(space::sub(space::position(&none.step(&to, 0.0, 0.011)), space::position(&to))) < 0.0001);
    // Smoothing: on the way there, and there in the end, never past it.
    let mut soft = Smooth::at(&start);
    let first = space::position(&soft.step(&to, 0.03, 0.011))[0] - space::position(&start)[0];
    assert!(first > 0.0 && first < 0.03, "{first}");
    let mut most = first;
    for _ in 0..100 {
        most = most.max(space::position(&soft.step(&to, 0.03, 0.011))[0] - space::position(&start)[0]);
    }
    assert!((most - 0.03).abs() < 0.0005 && most <= 0.03 + 0.0001, "{most}");
    // A hand shaking 1 cm at 15 Hz moves it far less than that.
    let mut shaken = Smooth::at(&start);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for i in 0..200 {
        let t = i as f32 * 0.011;
        let x = space::position(&shaken.step(&moved(&start, 0.01 * (t * 15.0 * std::f32::consts::TAU).sin()), 0.03, 0.011))[0];
        if i > 100 {
            (low, high) = (low.min(x), high.max(x));
        }
    }
    assert!(high - low < 0.008, "{}", high - low);
    // A longer constant, softer still.
    let (mut a, mut b) = (Smooth::at(&start), Smooth::at(&start));
    let (x, y) = (space::position(&a.step(&to, 0.02, 0.011))[0], space::position(&b.step(&to, 0.1, 0.011))[0]);
    assert!(x > y);
}

/// Enzo: "constantly vary so [...] we don't start to spot the individual springyness of each tile".
#[test]
fn a_tile_s_springiness_keeps_changing_and_differs_from_its_neighbours() {
    let at = |zone: Zone, t: f32| character(zone, t);
    for zone in Zone::WING {
        let values: Vec<f32> = (0..200).map(|i| at(zone, i as f32 * 0.25)).collect();
        assert!(values.iter().all(|v| v.abs() <= 1.0));
        let (low, high) = values.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(high - low > 0.8, "{zone:?} changes: {low} {high}");
    }
    for t in [0.0, 3.0, 17.0] {
        for (i, a) in Zone::WING.iter().enumerate() {
            for b in &Zone::WING[i + 1..] {
                assert!((at(*a, t) - at(*b, t)).abs() > 0.0001, "{a:?} {b:?} at {t}");
            }
        }
    }
}

/// A press read with SteamVR's times: `(hand, down at, up at)` in ms, the turns at `turns` (ms) and SteamVR telling each change at its own time.
fn run_read(buttons: &mut MenuButtons, t0: Instant, press: (usize, u64, u64), turns: &[u64]) -> Open {
    let (hand, from, to) = press;
    let mut open = buttons.open();
    for &ms in turns {
        let read: [ButtonRead; 2] = std::array::from_fn(|h| {
            let down = h == hand && (from..to).contains(&ms);
            // The last change at or before this turn: SteamVR's `fUpdateTime`, as the age the read gives.
            let changed = if h != hand || ms < from { 0 } else if ms < to { from } else { to };
            let update = -((ms - changed) as f32) / 1000.0;
            ButtonRead::from_steamvr(down, update, at(t0, ms))
        });
        open = buttons.step_read(read, at(t0, ms));
    }
    open
}

/// Enzo (2026-11-29): "I often get the Quick Menu's overlay when I wanted the wheel". The press is timed on SteamVR's own times of its press and its release,
/// not on the turns that saw them: a turn late by a frame or a stall changes nothing, either side of the hold.
#[test]
fn a_press_is_timed_on_steamvrs_times_not_on_late_turns() {
    let t0 = Instant::now();
    let hold = HOLD.as_millis() as u64;
    // At 72 Hz, turns every 14 ms; a press either side of the hold by 15 ms.
    let frames: Vec<u64> = (0..200).map(|k| k * 14).collect();
    assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 100 + hold - 15), &frames), Open::QuickMenu(1));
    assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 100 + hold + 15), &frames), Open::Wheel(1));
    // A busy turn: the release (20 ms before the hold) is seen 300 ms late. By the turns it was long; by SteamVR it was short, the Quick Menu.
    let late = [0, 14, 100, 114, 100 + hold + 280, 100 + hold + 300];
    assert_eq!(run_read(&mut fresh(t0), t0, (0, 100, 100 + hold - 20), &late), Open::QuickMenu(0));
    let mut by_turns = fresh(t0);
    assert_eq!(run(&mut by_turns, t0, &[], 0), Open::Closed);
    for ms in late {
        by_turns.step([(100..100 + hold - 20).contains(&ms), false], at(t0, ms));
    }
    assert_eq!(by_turns.open(), Open::Wheel(0), "what timing by the turns made of it");
    // The press itself seen late (a stall when it began): the hold counts from SteamVR's time of it, and the wheel comes when VRChat's did.
    let stalled = [0, 14, 100 + 250, 100 + hold + 5];
    let mut b = fresh(t0);
    assert_eq!(run_read(&mut b, t0, (1, 100, 5000), &stalled), Open::Wheel(1), "held past the hold from its own press");
    // A press both begun and let go between two turns that saw it: still the Quick Menu, at once.
    assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 220), &[0, 99, 150, 400]), Open::QuickMenu(1));
}

#[test]
fn steamvrs_time_of_a_change_is_believed_within_reason() {
    let read = Instant::now() + Duration::from_secs(10);
    let ago = read - ButtonRead::from_steamvr(true, -0.05, read).since;
    assert!(ago.abs_diff(Duration::from_millis(50)) < Duration::from_micros(1), "{ago:?}");
    for nonsense in [0.0, 0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(ButtonRead::from_steamvr(true, nonsense, read).since, read, "{nonsense}");
    }
    assert_eq!(ButtonRead::from_steamvr(false, -40.0, read).since, read - ButtonRead::FURTHEST);
}

/// Settings' hold time, and VRChat's own switch: with "Hold Quick Menu for Action Menu" off, a held button is the Quick Menu's, and nothing is closed
/// ahead of a wheel that will not come.
#[test]
fn the_hold_is_the_settings_and_vrchats_switch_is_followed() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    b.set_rule(Duration::from_millis(600), true, false);
    assert_eq!(run(&mut b, t0, &[(1, 100, 650)], 800), Open::QuickMenu(1), "550 ms is short at 600");
    assert_eq!(run(&mut b, t0, &[(1, 900, 950)], 1000), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 1100, 1720)], 1800), Open::Wheel(1));
    let mut b = fresh(t0);
    b.set_rule(HOLD, false, false);
    assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
    assert_eq!(run(&mut b, t0, &[(1, 400, 1400)], 1500), Open::QuickMenu(1), "a second held: still the Quick Menu, on that hand");
    // Settings' value is held within its range.
    let mut settings = orbiters_core::settings::OrbitSettings::default();
    assert_eq!(settings.wheel_hold(), HOLD);
    settings.vr_wheel_hold_ms = 5;
    assert_eq!(settings.wheel_hold(), Duration::from_millis(150));
    assert_eq!(hold_qm_value("oculus_touch"), Some("VRC_BINDING_STEAMVR_TOUCH_HOLD_QM_h2199240096"));
    assert_eq!(hold_qm_value("vive_controller"), None, "no such switch: VRChat's default");
    assert_eq!(vrchat_hold_opens_wheel("oculus_touch"), None, "tests read no registry");
}

/// Enzo's report of 2026-11-28 02:04 (menu should be off, ours taken as the Quick Menu): the Quick Menu opened by a 136 ms press, a click in it, and
/// VRChat's log 3 s later: `VP MainMenuWorlds OnPageShown()`. Nothing took the Quick Menu's parts away; its Main Menu stood there with them over it.
#[test]
fn the_main_menu_in_vrchats_log_takes_the_quick_menus_parts_away() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 236)], 300), Open::QuickMenu(0));
    // The log's line, read a second after its own second.
    b.main_menu_said(true, at(t0, 3300));
    assert_eq!(b.open(), Open::Closed, "the Quick Menu is not what shows");
    // The menu button now closes VRChat's Main Menu and opens nothing; the press after opens the Quick Menu.
    assert_eq!(run(&mut b, t0, &[(0, 5000, 5100)], 5200), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(0, 5300, 5400)], 5500), Open::QuickMenu(0));
    // Closed by its own X instead: the log says so, and the next press opens the Quick Menu (not taken as closing a Main Menu long gone).
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    b.main_menu_said(true, at(t0, 1300));
    b.main_menu_said(false, at(t0, 4000));
    assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::QuickMenu(1));
    // Opened straight by a double press: the second press closed ours, and the log only says it is so.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 260, 340)], 400), Open::Closed);
    b.main_menu_said(true, at(t0, 1400));
    assert_eq!(run(&mut b, t0, &[(0, 2000, 2100)], 2200), Open::Closed, "closes the Main Menu");
    // A line older than the last press says nothing of what that press did.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 2500, 2600)], 2700), Open::QuickMenu(1));
    b.main_menu_said(true, at(t0, 2000));
    assert_eq!(b.open(), Open::QuickMenu(1), "a Main Menu of before that press");
    // While a press is under way, its own release decides.
    let mut b = fresh(t0);
    b.step([false, true], at(t0, 3000));
    b.main_menu_said(true, at(t0, 3500));
    assert_eq!(b.step([false, false], at(t0, 3100)), Open::QuickMenu(1));
}

/// Two of the owner's reports of 2026-12-23, one after the other (batch 1235). The Quick Menu, a click on its Avatars: VRChat's Main Menu came up on a
/// page its log does not name, and the Quick Menu's parts stayed over it for 13 s, until the person said "Menu should be off". Then a short press closed
/// that Main Menu, was taken as opening the Quick Menu, and its parts stood over nothing for 14 s ("Quick menu should be on"). The lines are VRChat's own,
/// with their seconds; the presses are as read.
#[test]
fn the_main_menu_on_avatars_takes_the_parts_away_and_the_press_that_closes_it_opens_nothing() {
    const HELD: &str = "Debug      -  [VRCVrIkController] [IK Debug Log] Immobile status changed to:";
    let t0 = Instant::now();
    let mut world = orbiters_core::vrchat_log::WorldState::default();
    let mut still = |line: String| {
        if let Some(event) = orbiters_core::vrchat_log::parse_line(&line) {
            world.apply(&event);
        }
        world.held_still.still
    };
    let mut b = fresh(t0);
    // 48:25: the Quick Menu. 49:12: the click on Avatars, and the line, read a second after its own second.
    assert_eq!(run(&mut b, t0, &[(0, 100, 230)], 400), Open::QuickMenu(0));
    b.vrchat_got_a_click(at(t0, 47_400));
    let held = still(format!("2026.12.23 12:49:12 {HELD} True"));
    assert!(b.held_still_said(held, at(t0, 48_000), false));
    assert_eq!(b.open(), Open::Closed, "the Main Menu is what shows, whatever its page");
    // 49:40: a short press closes it. VRChat opens nothing.
    assert_eq!(run_span(&mut b, t0, &[(0, 76_000, 76_120)], 75_000, 76_400), Open::Closed, "it closed the Main Menu");
    let held = still(format!("2026.12.23 12:49:40 {HELD} False"));
    b.held_still_said(held, at(t0, 77_000), false);
    // The next one does.
    assert_eq!(run_span(&mut b, t0, &[(0, 97_000, 97_120)], 96_000, 97_400), Open::QuickMenu(0));
}

/// Batch 1235, the ghost: a press on a tile of VRChat's Quick Menu that opens its Main Menu takes ours away on the next turn, before its log says a word; its
/// log then confirms it, and the short press that closes the Main Menu opens nothing.
#[test]
fn a_press_on_a_tile_that_opens_the_main_menu_takes_the_parts_away_at_once() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 230)], 1000), Open::QuickMenu(0));
    b.vrchat_got_a_click(at(t0, 1000));
    b.main_menu_pressed();
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true));
    b.log_silent(true, at(t0, 1600));
    assert!(b.main_menu(), "its log has had no time to say so");
    assert!(b.held_still_said(true, at(t0, 1900), false));
    b.log_silent(true, at(t0, 9000));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true), "said by its log: no silence takes it back");
    assert_eq!(run_span(&mut b, t0, &[(0, 10_000, 10_120)], 9500, 10_400), Open::Closed, "it closed the Main Menu");
    assert_eq!(run_span(&mut b, t0, &[(0, 12_000, 12_120)], 11_000, 12_400), Open::QuickMenu(0));
}

/// It pressed something else after all: VRChat's log, which tells of its Main Menu, says nothing, and the Quick Menu the person opened has its parts again.
/// Where the log cannot tell, they stay away; with nothing up, a press opens nothing.
#[test]
fn a_press_taken_for_the_main_menu_is_taken_back_when_the_log_says_nothing() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    run(&mut b, t0, &[(1, 100, 230)], 1000);
    b.main_menu_pressed();
    b.log_silent(false, at(t0, 8000));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true), "its log cannot tell: away is better than unasked");
    b.log_silent(true, at(t0, 8000));
    assert_eq!((b.open(), b.main_menu()), (Open::QuickMenu(1), false));
    // The menu button pressed meanwhile closed that Quick Menu: nothing comes back.
    let mut b = fresh(t0);
    run(&mut b, t0, &[(1, 100, 230)], 1000);
    b.main_menu_pressed();
    assert_eq!(run_span(&mut b, t0, &[(1, 1500, 1600)], 1100, 1800), Open::Closed);
    b.log_silent(true, at(t0, 8000));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, false));
    let mut b = fresh(t0);
    b.main_menu_pressed();
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, false), "no Quick Menu, no tile of it");
}

/// VRChat's log read five times a second: its line's whole second, narrowed by the read before it that did not have it.
#[test]
fn a_line_of_the_log_is_no_older_than_the_read_before_it() {
    let now = Instant::now() + Duration::from_secs(10);
    assert_eq!(log_line_end(None, None, now), log_second_end(None, now));
    let after = now - Duration::from_millis(200);
    let end = log_line_end(None, Some(after), now);
    assert!(end >= log_second_end(None, now).min(now + Duration::from_secs(1)) && end <= now + Duration::from_secs(1));
    assert!(end - Duration::from_secs(1) >= after - LOG_KEPT_BACK, "the second it is taken in begins no sooner than that read");
}

/// VRChat holds the player still for more than its Main Menu (batch 1235: its camera flying, for a quarter of an hour in the owner's logs, and what a
/// world does): with nothing seen that opens the Main Menu, the Quick Menu's parts stay.
#[test]
fn a_player_held_still_with_no_click_on_the_quick_menu_takes_nothing_away() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 230)], 400), Open::QuickMenu(0));
    assert!(!b.held_still_said(true, at(t0, 6000), false), "nothing pressed");
    assert_eq!(b.open(), Open::QuickMenu(0));
    b.held_still_said(false, at(t0, 8000), false);
    b.vrchat_got_a_click(at(t0, 9000));
    assert!(!b.held_still_said(true, at(t0, 12_000), false), "a click two seconds before");
    assert_eq!((b.open(), b.main_menu()), (Open::QuickMenu(0), false));
    // A page its log names is VRChat's word, and it stays through the pages it does not name.
    assert!(b.held_still_said(true, at(t0, 14_000), true));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true));
    b.held_still_said(false, at(t0, 20_000), false);
    assert!(!b.main_menu());
}

/// The click may come in the very second of the press that opened the Quick Menu: the line's second cannot say which was last, the click can.
#[test]
fn a_click_after_the_press_makes_the_line_of_that_second_newer_than_the_press() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 200, 300)], 500), Open::QuickMenu(0));
    b.vrchat_got_a_click(at(t0, 700));
    assert!(b.held_still_said(true, at(t0, 1000), false));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true));
    // A press after the click is the newer: it closed the Main Menu, and what it opened next stands.
    let mut b = fresh(t0);
    run(&mut b, t0, &[(0, 200, 300)], 500);
    b.vrchat_got_a_click(at(t0, 600));
    run_span(&mut b, t0, &[(0, 700, 760)], 511, 900);
    assert!(!b.held_still_said(true, at(t0, 1000), false));
}

/// The click that opens the Main Menu in the very second of the press that opened the Quick Menu: the line's second cannot say which came last, so it is
/// passed over then; with nothing pressed since, and the log not taking it back, it stands.
#[test]
fn a_main_menu_its_log_still_says_is_up_is_believed_once_no_press_is_newer() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 900), Open::QuickMenu(0));
    b.main_menu_said(true, at(t0, 1000));
    assert_eq!(b.open(), Open::QuickMenu(0), "the press may be the newer");
    for ms in (1100..2500).step_by(100) {
        b.main_menu_still(true, at(t0, ms));
        assert_eq!(b.open(), Open::QuickMenu(0), "{ms}");
    }
    b.main_menu_still(true, at(t0, 2700));
    assert_eq!((b.open(), b.main_menu()), (Open::Closed, true));
    // Said once: nothing is written down again each turn.
    let kept = b.journal.len();
    b.main_menu_still(true, at(t0, 2800));
    assert_eq!(b.journal.len(), kept);
    // A press closes it; what the log said before that press is not believed again before it had the time to say otherwise.
    assert_eq!(run_span(&mut b, t0, &[(0, 5000, 5100), (0, 5600, 5700)], 4900, 5800), Open::QuickMenu(0));
    b.main_menu_still(true, at(t0, 6500));
    assert_eq!(b.open(), Open::QuickMenu(0));
}

/// A click on VRChat's Quick Menu's panel at `ms` (hand 1 pointing at hand 0's menu unless said).
fn click(b: &mut MenuButtons, t0: Instant, ms: u64) {
    b.quick_menu_activated(at(t0, ms), 0);
}

/// A line of VRChat's stamped with the second from `second_ms` (whole seconds), read at `read`.
fn line(b: &mut MenuButtons, t0: Instant, second_ms: u64, room: bool, read: u64) -> Option<Instant> {
    b.vrchat_moved_player(at(t0, second_ms + 1000), room, at(t0, read))
}

/// Enzo, 2026-12-08 (0.3.14-nightly.14): "When I click the button respawn in the quick menu it closes it but not the overlay menu." His session: the
/// Quick Menu opened by a tap, VRChat got a click at 02:47:44, its log wrote `Setting seated play mode: False` in that very second, every look at the eye's
/// picture said "row not in view", and ours stayed until his next press (which VRChat took as opening its menu again: out of step). A seat's line closes
/// ours only after a click on the Quick Menu's panel (a seat may leave it up); a room left or joined closes it.
#[test]
fn vrchat_moving_the_player_closes_the_quick_menus_parts() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 236)], 300), Open::QuickMenu(0));
    // The nominal Respawn: its click at 2.5 s, the line names that second and is read a little after it.
    click(&mut b, t0, 2500);
    assert_eq!(line(&mut b, t0, 2000, false, 3200), Some(at(t0, 2600)), "taken CLICK_TO_LINE after the click");
    assert_eq!(b.open(), Open::Closed, "VRChat closed its Quick Menu: ours go");
    assert!(b.why().contains("Respawn"), "{}", b.why());
    assert_eq!(b.activations(), 0, "a click counts once");
    // The next tap opens it again, not taken as closing it.
    assert_eq!(run_span(&mut b, t0, &[(0, 4000, 4100)], 3300, 4200), Open::QuickMenu(0));
    // A seat with VRChat's Quick Menu up: the same line, no click on the menu. Ours stay.
    assert_eq!(line(&mut b, t0, 5000, false, 6200), None);
    assert_eq!(run_span(&mut b, t0, &[], 6200, 8400), Open::QuickMenu(0), "a station: VRChat's Quick Menu stays up");
    // A click that came after the line's second did not cause it.
    click(&mut b, t0, 9500);
    assert_eq!(line(&mut b, t0, 8000, false, 9600), None);
    assert_eq!(run_span(&mut b, t0, &[], 9600, 11800), Open::QuickMenu(0));
    // Go Home: a room left closes it, click seen or not.
    assert_eq!(line(&mut b, t0, 12000, true, 13100), Some(at(t0, 12000)), "no click: the start of its second");
    assert_eq!(b.open(), Open::Closed);
    assert!(b.why().contains("room"), "{}", b.why());
    // The join that follows a room left (a rejoin) has nothing more to close, and a tap during the load opens the Quick Menu.
    line(&mut b, t0, 13000, true, 14100);
    assert_eq!(run_span(&mut b, t0, &[(1, 15000, 15100)], 14100, 15200), Open::QuickMenu(1));
    // The world's arrival, a spawn's seated line with no click, leaves it.
    assert_eq!(line(&mut b, t0, 18000, false, 19100), None);
    assert_eq!(run_span(&mut b, t0, &[], 19100, 21300), Open::QuickMenu(1));
    // A rejoin's lines older than that tap say nothing of it: put before it, the tap opens what it closed.
    line(&mut b, t0, 13800, true, 21400);
    assert_eq!(b.open(), Open::QuickMenu(1), "a room from before the tap that opened it");
    // A wheel lives on its held button: a move does not take it.
    let mut b = fresh(t0);
    b.step([true, false], at(t0, 100));
    assert_eq!(b.step([true, false], at(t0, 100) + HOLD + Duration::from_millis(50)), Open::Wheel(0));
    assert_eq!(b.step([false, false], at(t0, 100) + HOLD + Duration::from_millis(100)), Open::Wheel(0), "let go: it stays");
    line(&mut b, t0, 2000, true, 3100);
    assert_eq!(b.open(), Open::Wheel(0));
}

/// The fast Respawn (verification of b1208, R2): the Quick Menu opened and its Respawn clicked within one second of the clock's, the line of that second
/// read after. The click on the Quick Menu's panel, after the press, tells the move from the press.
#[test]
fn a_respawn_within_the_second_the_quick_menu_opened_closes_it() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 1100, 1180)], 1250), Open::QuickMenu(0));
    click(&mut b, t0, 1700);
    assert!(line(&mut b, t0, 1000, false, 2300).is_some());
    assert_eq!(b.open(), Open::Closed, "Respawn clicked 0.6 s after the opening tap");
    // A room left in the second of the tap that opened the Quick Menu, no click: the tap is taken as after it ("Menu should be off" clears it if not).
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 1100, 1180)], 1250), Open::QuickMenu(0));
    line(&mut b, t0, 1000, true, 2300);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // Read while the menu button is held: that press found VRChat's menu gone, and its release opens it.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    b.quick_menu_activated(at(t0, 1500), 1);
    b.step([false, true], at(t0, 3000));
    assert!(line(&mut b, t0, 1000, false, 3050).is_some());
    assert_eq!(b.open(), Open::Closed, "nothing up while the press is held");
    assert_eq!(b.step([false, false], at(t0, 3100)), Open::QuickMenu(1), "the Respawn had closed VRChat's menu: that tap opened it again");
}

/// The Respawn's line read after the tap that followed it (verification of b1208, R2, the other order): the tap was taken as closing the Quick Menu,
/// VRChat had nothing up then and opened it. Once the line tells, ours open again.
#[test]
fn a_respawn_read_after_the_next_tap_reopens_the_quick_menu() {
    let t0 = Instant::now();
    for tap in [3500, 2900] {
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
        click(&mut b, t0, 2300);
        assert_eq!(run_span(&mut b, t0, &[(0, tap, tap + 80)], 250, tap + 200), Open::Closed, "taken as closing it");
        line(&mut b, t0, 2000, false, tap + 700);
        assert_eq!(b.open(), Open::QuickMenu(0), "the Respawn at 2.3 s closed VRChat's, the tap at {tap} ms opened it");
        // The next tap closes both.
        assert_eq!(run_span(&mut b, t0, &[(0, tap + 1000, tap + 1080)], tap + 800, tap + 1200), Open::Closed);
    }
    // Read before the tap: closed at once, the tap opens it.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
    click(&mut b, t0, 2300);
    line(&mut b, t0, 2000, false, 3100);
    assert_eq!(run_span(&mut b, t0, &[(0, 3500, 3580)], 3100, 3700), Open::QuickMenu(0));
    // A tap that closed the Quick Menu before a move that came later: the move had nothing to close.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
    assert_eq!(run_span(&mut b, t0, &[(0, 1000, 1080)], 250, 1200), Open::Closed);
    line(&mut b, t0, 2000, true, 3100);
    assert_eq!(b.open(), Open::Closed);
}

/// The re-check of 7085cb22 (b1208), a: a click counted as the Respawn's only where its laser was on VRChat's Quick Menu's panel, before the line,
/// and not long before its second. VRChat's Quick Menu is up throughout each (a station or a seat leaves it): ours stay.
#[test]
fn only_a_click_on_the_quick_menu_before_the_line_is_a_respawn() {
    let t0 = Instant::now();
    let open = |t0| {
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
        b
    };
    // A click aimed away from the menu is no activation at all (laser_on_quick_menu): a station's line, second 2, read at 2.2, finds none.
    let mut b = open(t0);
    assert_eq!(line(&mut b, t0, 2000, false, 2200), None);
    // An unrelated click at 2.7, even on the menu's panel, after the line was read: it did not cause it, and the line is not judged again.
    click(&mut b, t0, 2700);
    assert_eq!(run_span(&mut b, t0, &[], 2700, 5000), Open::QuickMenu(0), "VRChat's menu stays up through the station");
    // A click elsewhere on the menu, a non-Respawn button, at 1.0, then sitting (the station's line, second 2): too long before.
    let mut b = open(t0);
    click(&mut b, t0, 1000);
    assert_eq!(line(&mut b, t0, 2000, false, 2400), None);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // A station entered with no click at all.
    let mut b = open(t0);
    assert_eq!(line(&mut b, t0, 2000, false, 2300), None);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // The clicks that count for a line of second 2: from CLICK_TO_LINE and the clocks' slack before it to the end of its second, and before the read.
    for (ms, counts) in [(1740, false), (1760, true), (2500, true), (3140, true), (3160, false)] {
        let mut b = open(t0);
        click(&mut b, t0, ms);
        assert_eq!(line(&mut b, t0, 2000, false, 3300).is_some(), counts, "a click at {ms} ms");
    }
    // Known: a click elsewhere on the menu within the line's own second cannot be told from the Respawn's (both logs say whole seconds).
    let mut b = open(t0);
    click(&mut b, t0, 2050);
    assert!(line(&mut b, t0, 2000, false, 2600).is_some());
    assert_eq!(b.open(), Open::Closed);
    // A click on the panel of a hand whose Quick Menu was not up then: no Respawn of that menu.
    let mut b = open(t0);
    b.quick_menu_activated(at(t0, 2500), 1);
    assert_eq!(line(&mut b, t0, 2000, false, 3200), None);
    assert_eq!(b.open(), Open::QuickMenu(0));
}

/// The re-check of 7085cb22 (b1208), b: the Respawn's line read after taps that followed it. What shows is what those taps did after the Respawn, in
/// order; a late line reopens ours only where that replay says VRChat's menu is open now.
#[test]
fn taps_after_a_respawn_read_late_are_done_again_after_it() {
    let t0 = Instant::now();
    let open = |t0| {
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
        b
    };
    // Respawn click 2.300, reopening tap 2.450, log read 3.300: VRChat's menu is open, ours too.
    let mut b = open(t0);
    click(&mut b, t0, 2300);
    assert_eq!(run_span(&mut b, t0, &[(0, 2450, 2520)], 250, 3300), Open::Closed, "taken as closing it, until the line");
    line(&mut b, t0, 2000, false, 3300);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // Taps at 2.750 and 3.250 before the read: VRChat's opened again and closed again.
    let mut b = open(t0);
    click(&mut b, t0, 2300);
    assert_eq!(run_span(&mut b, t0, &[(0, 2750, 2820), (0, 3250, 3290)], 250, 3300), Open::QuickMenu(0));
    line(&mut b, t0, 2000, false, 3300);
    assert_eq!(b.open(), Open::Closed);
    // An ordinary click on the menu, a station, an intended close, then the late line: nothing reopens.
    let mut b = open(t0);
    click(&mut b, t0, 800);
    assert_eq!(run_span(&mut b, t0, &[(0, 2500, 2580)], 250, 3300), Open::Closed, "the intended close");
    assert_eq!(line(&mut b, t0, 2000, false, 3300), None);
    assert_eq!(b.open(), Open::Closed);
    // A tap in the time from the click to CLICK_TO_LINE after it is taken as before the Respawn; one later, after it.
    for (tap, after) in [(2350, false), (2450, true)] {
        let mut b = open(t0);
        click(&mut b, t0, 2300);
        run_span(&mut b, t0, &[(0, tap, tap + 30)], 250, 3300);
        line(&mut b, t0, 2000, false, 3300);
        assert_eq!(b.open(), if after { Open::QuickMenu(0) } else { Open::Closed }, "a tap at {tap} ms");
    }
    // Read long after (the reader was busy): no wait that runs out, the line takes its place among the taps.
    let mut b = open(t0);
    click(&mut b, t0, 2300);
    run_span(&mut b, t0, &[(0, 2600, 2680)], 250, 9000);
    line(&mut b, t0, 2000, false, 9000);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // ... but not once older than what is kept.
    let mut b = open(t0);
    click(&mut b, t0, 2300);
    let late = 2300 + KEPT_FOR_MOVES.as_millis() as u64 + 2000;
    run_span(&mut b, t0, &[(0, 2600, 2680)], 250, late);
    assert_eq!(line(&mut b, t0, 2000, false, late), None);
    assert_eq!(b.open(), Open::Closed);
}

/// The re-check of 7085cb22 (b1208), c: two moves of one kind between two reads each keep their time, rooms and Respawns are taken in the log's order,
/// and each goes where it happened among the taps.
#[test]
fn moves_read_together_each_take_their_own_place() {
    let t0 = Instant::now();
    // Two Respawns: clicks at 1.3 and 2.3, a tap after each (1.6, 2.6) opening VRChat's menu again; both lines read at 3.2. VRChat's is open.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 1600, 1680), (0, 2600, 2680)], 3200), Open::QuickMenu(0), "three taps, taken as open, close, open");
    click(&mut b, t0, 1300);
    click(&mut b, t0, 2300);
    assert_eq!(line(&mut b, t0, 1000, false, 3200), Some(at(t0, 1400)));
    assert_eq!(line(&mut b, t0, 2000, false, 3200), Some(at(t0, 2400)), "the second click counts: the first move's place shows its menu was up then");
    assert_eq!(b.open(), Open::QuickMenu(0));
    // A join (second 2) with the Quick Menu opened at 2.25 during it and an ordinary tab of it clicked at 2.75, read at 3.2: the join is placed at the
    // start of its second, the click is not its evidence, and our parts stay open with VRChat's menu (re-check of 113847bf).
    let mut b = fresh(t0);
    assert_eq!(run_span(&mut b, t0, &[(0, 2250, 2330)], 0, 3200), Open::QuickMenu(0));
    click(&mut b, t0, 2750);
    assert_eq!(line(&mut b, t0, 2000, true, 3200), Some(at(t0, 2000)));
    assert_eq!(b.open(), Open::QuickMenu(0));
    assert_eq!(b.activations(), 1, "the click is left for a seated line");
    // A room left (second 1) and a Respawn (click 2.3, second 2), taps at 2.1 and 2.6 between them, read together at 3.2: open.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 2100, 2180), (0, 2600, 2680)], 3200), Open::QuickMenu(0));
    click(&mut b, t0, 2300);
    line(&mut b, t0, 1000, true, 3200);
    line(&mut b, t0, 2000, false, 3200);
    assert_eq!(b.open(), Open::QuickMenu(0), "room closed at 1.0, tap 2.1 opened, Respawn 2.4 closed, tap 2.6 opened");
    // Room left (second 3) with a tap in its second, taken as after it; joined (second 5), which closes again; the menu opened after the join stays
    // through the spawn's seated line (a join is logged 7 to 56 s before the spawn).
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 3500, 3580)], 3700), Open::Closed);
    line(&mut b, t0, 3000, true, 4100);
    assert_eq!(b.open(), Open::QuickMenu(0), "the tap in the room's second is taken as after it");
    line(&mut b, t0, 5000, true, 6100);
    assert_eq!(b.open(), Open::Closed);
    assert_eq!(run_span(&mut b, t0, &[(1, 6500, 6580)], 6100, 6700), Open::QuickMenu(1));
    assert_eq!(line(&mut b, t0, 30000, false, 30200), None);
    assert_eq!(run_span(&mut b, t0, &[], 30200, 30400), Open::QuickMenu(1));
}

/// The test of where a click lands: VRChat's laser on the Quick Menu's panel, margin included, and not beside it, away from it, or behind.
#[test]
fn a_click_is_on_the_quick_menu_where_vrchats_laser_meets_its_panel() {
    // The menu facing +Z, half a metre ahead of a laser at the origin pointing along −Z.
    let unit = 0.6336 / 704.0;
    let menu = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, -0.5]), unit };
    let laser = |x: f32, y: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.0 + y, 0.0]);
    assert!(laser_on_quick_menu(&menu, &laser(0.0, 0.0)), "its middle");
    assert!(laser_on_quick_menu(&menu, &laser((352.0 + QM_PANEL_MARGIN - 5.0) * unit, 0.0)), "within the margin");
    assert!(!laser_on_quick_menu(&menu, &laser((352.0 + QM_PANEL_MARGIN + 5.0) * unit, 0.0)), "beside it");
    assert!(!laser_on_quick_menu(&menu, &laser(0.0, -(262.0 + QM_PANEL_MARGIN + 5.0) * unit)), "below it");
    // Pointing sideways, or away from it.
    let sideways = space::from_axes([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    assert!(!laser_on_quick_menu(&menu, &sideways));
    let away = space::from_axes([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
    assert!(!laser_on_quick_menu(&menu, &away));
    // VRChat's Touch laser points 40 degrees under the controller's −Z: a controller held level below the menu reaches it.
    let held = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0 + 0.5 * 40f32.to_radians().tan(), 0.0]);
    assert!(laser_on_quick_menu(&menu, &space::vrchat_touch_laser(&held)));
    assert!(!laser_on_quick_menu(&menu, &space::vrchat_touch_laser(&laser(0.0, 0.0))), "held level at its height: the laser goes under it");
}

#[test]
fn the_headset_coming_off_closes_what_was_taken_as_open() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
    b.headset_off();
    assert_eq!(b.open(), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(0, 400, 500)], 600), Open::QuickMenu(0), "the next press opens it, not inside out");
}

/// Batch 1130 L, item 1 (Enzo: "with VRChat's quick menu or big menu open, a long press of the menu button shows our wheel overlay. It must not"). What
/// VRChat itself did in the SteamVR sandbox on 2026-11-30, with nothing of ours sending it anything (shots/L/campaign/sheet-12-A-noapp, 13-B, 18-CD, 25-E):
/// its Quick Menu up on a hand, a 1.5 s hold of that hand's button showed nothing new while held and closed the Quick Menu at the release, no wheel; a hold of
/// the other hand did nothing at all; its Main Menu up, a hold of either hand did nothing at all. These do the same: in no case does the wheel's ring come
/// over an open menu. Before, the wheel came at the hold over every one of them (and an OSC toggle was sent to VRChat to close its Quick Menu ahead).
#[test]
fn a_held_press_over_an_open_menu_opens_no_wheel_as_vrchat_does() {
    let t0 = Instant::now();
    for (qm, held) in [(1, 1), (1, 0), (0, 0), (0, 1)] {
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(qm, 0, 120)], 300), Open::QuickMenu(qm));
        let hold = &[(held, 1500, 3000)];
        assert_eq!(run_span(&mut b, t0, hold, 1400, 1500 + HOLD.as_millis() as u64 + 20), Open::QuickMenu(qm), "Quick Menu on {qm}, {held} held past the hold: no wheel");
        assert_eq!(run_span(&mut b, t0, hold, 1500 + HOLD.as_millis() as u64 + 31, 2900), Open::QuickMenu(qm), "nor later while held");
        let after = run_span(&mut b, t0, hold, 2911, 3300);
        if qm == held {
            assert_eq!(after, Open::Closed, "its own hand: closed at the release, no wheel");
        } else {
            assert_eq!(after, Open::QuickMenu(qm), "the other hand: nothing at all");
        }
    }
    // The Main Menu (as VRChat's log says), a hold of either hand: nothing; then a tap closes it and opens nothing; the next tap is the Quick Menu.
    let mut b = fresh(t0);
    b.main_menu_said(true, t0);
    assert_eq!(run_span(&mut b, t0, &[(1, 1000, 2500)], 900, 2400), Open::Closed, "no wheel over the Main Menu while held");
    assert_eq!(run_span(&mut b, t0, &[(1, 1000, 2500)], 2411, 2700), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(0, 3000, 4500)], 4700), Open::Closed, "nor with the other hand");
    assert!(b.main_menu(), "the Main Menu is still up");
    assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::Closed, "a tap closes it");
    assert_eq!(run(&mut b, t0, &[(1, 5400, 5500)], 5600), Open::QuickMenu(1));
    // With nothing up, a hold is the wheel, and it stays after the release, as VRChat's does.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 1600)], 1800), Open::Wheel(0));
}

/// Batch 1130 L: VRChat's own hold, measured in the SteamVR sandbox (Touch controllers, presses timed by the sandbox's controller): 225 and 230 ms always its
/// Quick Menu, 235 ms once in four its wheel, 240 ms and longer always its wheel. The campaign's `holds-around-threshold` case (200, 260, 330 ms) showed the
/// earlier default of 400 ms taking 260 and 330 ms holds for the Quick Menu while VRChat opened its wheel: Enzo's "I often get the Quick Menu's overlay
/// when I wanted the wheel".
#[test]
fn the_default_hold_is_vrchats_measured_one() {
    let t0 = Instant::now();
    let settings = orbiters_core::settings::OrbitSettings::default();
    let mut by = |hold: Duration, ms: u64| {
        let mut b = fresh(t0);
        b.set_rule(hold, true, false);
        run_read(&mut b, t0, (1, 100, 100 + ms), &(0..200).map(|k| k * 14).collect::<Vec<_>>())
    };
    for (ms, vrchat) in [(200, Open::QuickMenu(1)), (225, Open::QuickMenu(1)), (230, Open::QuickMenu(1)), (240, Open::Wheel(1)), (260, Open::Wheel(1)), (330, Open::Wheel(1)), (520, Open::Wheel(1))] {
        assert_eq!(by(settings.wheel_hold(), ms), vrchat, "{ms} ms with the default hold");
    }
    let earlier = Duration::from_millis(u64::from(orbiters_core::settings::OrbitSettings::EARLIER_WHEEL_HOLD_MS));
    assert_eq!(by(earlier, 260), Open::QuickMenu(1), "what the earlier default made of 260 ms, while VRChat showed its wheel");
    assert_eq!(by(earlier, 330), Open::QuickMenu(1));
}

/// Batch 1130 L: with VRChat's double tap on (Enzo's `VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2` is 1), a second tap within about 155 ms of the first's release opens
/// its Main Menu: the first tap's Quick Menu shows for a moment and the Main Menu takes its place (sandbox: 115 to 160 ms after the release opened it, 157 to
/// 169 ms did not). Ours: the Quick Menu's parts go at the second release, not a second or two later when the log says so; the next tap closes the Main Menu.
#[test]
fn a_double_tap_is_vrchats_main_menu_at_once() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    b.set_rule(HOLD, true, true);
    assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380)], 500), Open::Closed);
    assert!(b.main_menu(), "the Main Menu, at once");
    b.seen_open(1);
    assert_eq!(b.open(), Open::Closed, "its Quick Menu's tabs seen for a moment as it turns into the Main Menu are not it");
    assert_eq!(run(&mut b, t0, &[(1, 1000, 1100)], 1200), Open::Closed, "the next tap closes the Main Menu, nothing opens");
    assert!(!b.main_menu());
    assert_eq!(run(&mut b, t0, &[(1, 1500, 1600)], 1700), Open::QuickMenu(1));
    // Further apart, two taps: open, then closed. Off in VRChat: the same.
    assert_eq!(run(&mut b, t0, &[(1, 2000, 2080)], 2200), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 2500, 2580), (1, 2760, 2840)], 3000), Open::Closed);
    assert!(!b.main_menu(), "180 ms after the release: two taps");
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380)], 500), Open::Closed);
    assert!(!b.main_menu(), "VRChat's double tap off: two taps");
    // A third tap right after a double tap is a first again.
    let mut b = fresh(t0);
    b.set_rule(HOLD, true, true);
    assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380), (1, 500, 580)], 700), Open::Closed);
    assert!(!b.main_menu(), "the third tap closed the Main Menu");
    assert_eq!(run(&mut b, t0, &[(1, 700, 780)], 800), Open::QuickMenu(1), "and the fourth, right after, is a first tap again: the Quick Menu");
    // A log line of that second, read after the taps, says nothing of the last one.
    b.main_menu_said(true, at(t0, 1500));
    assert_eq!(b.open(), Open::QuickMenu(1));
}

/// Batch 1130 L, campaign case `both-hands-at-once`: both buttons pressed together (2 and 6 ms apart, the right first), VRChat's menu came on the right
/// both times; ours took the left (the first hand looked at). Now: the one SteamVR has first, the right on a tie.
#[test]
fn both_buttons_together_are_the_first_pressed_or_the_right() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    b.step_read([ButtonRead { down: true, since: at(t0, 100) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 110));
    assert_eq!(b.step_read([ButtonRead { down: false, since: at(t0, 210) }, ButtonRead { down: false, since: at(t0, 210) }], at(t0, 220)), Open::QuickMenu(1), "a tie: the right");
    let mut b = fresh(t0);
    b.step_read([ButtonRead { down: true, since: at(t0, 100) }, ButtonRead { down: true, since: at(t0, 106) }], at(t0, 110));
    assert_eq!(b.step_read([ButtonRead { down: false, since: at(t0, 210) }, ButtonRead { down: false, since: at(t0, 210) }], at(t0, 220)), Open::QuickMenu(0), "the left first by 6 ms: the left");
    let mut b = fresh(t0);
    b.step_read([ButtonRead { down: true, since: at(t0, 106) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 110));
    assert_eq!(b.step_read([ButtonRead { down: true, since: at(t0, 106) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 100 + HOLD.as_millis() as u64 + 20)), Open::Wheel(1), "held 362 ms, the right first: VRChat's wheel on the right");
}

/// Batch 1130 L, item 4: the campaign's recordings in the SteamVR sandbox (`testdata/menu-campaign-1130.json`: the menu buttons' edges as sent, the stick's
/// walking, and what VRChat showed at moments read from timed eye frames), fed to the buttons as SteamVR gives them, a turn every 11 ms: at each of those
/// moments, what is taken as open is what VRChat showed. The same kinds of moments went wrong live with 0.3.13-dev.1 (the campaign's "before" run: our ring
/// over VRChat's Main Menu and beside its Quick Menu, the Quick Menu's parts around its wheel after 260 and 330 ms holds, both buttons together taken as the
/// left's, the other hand's tap over the wheel taken as closing it only, the Quick Menu's parts over the Main Menu a second after a double tap).
#[test]
fn the_campaigns_recorded_timelines_follow_vrchat() {
    let data: serde_json::Value = serde_json::from_str(include_str!("../testdata/menu-campaign-1130.json")).expect("the recordings");
    let t0 = Instant::now() + Duration::from_secs(10);
    let at_ms = |ms: i64| if ms >= 0 { t0 + Duration::from_millis(ms as u64) } else { t0 - Duration::from_millis(ms.unsigned_abs()) };
    let mut wrong = Vec::new();
    let cases = data["cases"].as_array().expect("cases");
    assert!(cases.len() >= 13);
    for case in cases {
        let name = case["name"].as_str().unwrap_or_default();
        let edges: Vec<(i64, usize, bool)> = case["edges"].as_array().unwrap().iter().map(|e| (e[0].as_i64().unwrap(), e[1].as_u64().unwrap() as usize, e[2].as_bool().unwrap())).collect();
        let walks: Vec<(i64, i64)> = case["walks"].as_array().map(|w| w.iter().map(|w| (w[0].as_i64().unwrap(), w[1].as_i64().unwrap())).collect()).unwrap_or_default();
        let vrchat: Vec<(i64, String)> = case["vrchat"].as_array().unwrap().iter().map(|v| (v[0].as_i64().unwrap(), v[1].as_str().unwrap().to_owned())).collect();
        let from = edges[0].0 - 100;
        let until = vrchat.last().unwrap().0 + 50;
        let mut b = fresh(at_ms(from - 11));
        b.set_rule(HOLD, true, case["double_tap"].as_bool().unwrap_or(false));
        let mut checks = vrchat.iter().peekable();
        let mut ms = from;
        while ms <= until {
            let read: [ButtonRead; 2] = std::array::from_fn(|h| {
                let last = edges.iter().filter(|e| e.1 == h && e.0 <= ms).last();
                ButtonRead { down: last.is_some_and(|e| e.2), since: at_ms(last.map_or(from, |e| e.0)) }
            });
            b.step_read(read, at_ms(ms));
            if walks.iter().any(|(a, _)| ms - 11 < *a && *a <= ms) {
                b.walking();
            }
            while let Some((t, shows)) = checks.peek() {
                if *t > ms {
                    break;
                }
                let ours = match b.open() {
                    Open::Wheel(_) if b.wheels() == [true, true] => "wheels".to_owned(),
                    Open::QuickMenu(h) => format!("qm{h}"),
                    Open::Wheel(h) => format!("wheel{h}"),
                    Open::Closed if b.main_menu() => "main".to_owned(),
                    Open::Closed => "none".to_owned(),
                };
                if ours != *shows {
                    wrong.push(format!("{name} at {t} ms: VRChat showed {shows}, taken as {ours} ({})", b.why()));
                }
                checks.next();
            }
            ms += 11;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("
"));
}

/// Round 2 of batch 1130 L, the "opposite forever" state: our app started while VRChat's wheel was up on the right (ours took nothing as open). A tap closes
/// VRChat's wheel and ours took it as opening the Quick Menu; from then on each tap kept them opposite. With the trusted looks (`qm_buttons`), the look after
/// that opening finds nothing and ours closes: the very next tap is in step. The other way (ours a wheel VRChat does not have): its tap opens VRChat's Quick
/// Menu, ours closes, and the look after it finds the tabs.
#[test]
fn a_disagreement_does_not_outlive_the_next_tap() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    // VRChat: wheel on the right. Ours: nothing. A tap: VRChat closes its wheel; ours opens the Quick Menu.
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    // The looks after that opening find nothing (VRChat has nothing up): not opened.
    b.not_opened();
    assert_eq!(b.open(), Open::Closed, "in step with VRChat again");
    assert_eq!(run(&mut b, t0, &[(1, 1000, 1100)], 1200), Open::QuickMenu(1), "the next tap opens both");
    // Ours a wheel that VRChat does not have: the tap closes ours and opens VRChat's Quick Menu, which the look after the press finds.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 600)], 700), Open::Wheel(0));
    assert_eq!(run(&mut b, t0, &[(0, 800, 900)], 1000), Open::Closed);
    b.seen_open(0);
    assert_eq!(b.open(), Open::QuickMenu(0));
    // Not over a press under way: its own rules decide.
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    b.step([false, true], at(t0, 400));
    b.not_opened();
    assert_eq!(b.open(), Open::QuickMenu(1));
}

/// Production 60106 ("Menu opening when i close vrc menu"): VRChat's Quick Menu was up with ours taken as closed, the look that found it came 3 ms into the
/// press that closed it, and was dropped for that press: its release opened ours over nothing, and each press after it kept them opposite for ten seconds.
#[test]
fn a_menu_seen_as_a_press_begins_is_what_that_press_closes() {
    use crate::overlay::orbit::qm_buttons::Verdict;
    let t0 = Instant::now();
    let seen_at_press = |hand: usize, ms: u64| {
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200), (1, 1000, 1100)], 1200), Open::Closed);
        let down = std::array::from_fn(|h| h == hand);
        b.step(down, at(t0, 2400));
        b.apply_look(Verdict::There, Some(1));
        assert_eq!(b.open(), Open::Closed, "nothing of ours flashes up for the length of the press");
        b.step(down, at(t0, 2400 + ms - 1));
        assert_eq!(b.open(), Open::Closed, "nor a wheel: VRChat opens none over its Quick Menu");
        b.step([false; 2], at(t0, 2400 + ms));
        b
    };
    let mut b = seen_at_press(1, 150);
    assert_eq!(b.open(), Open::Closed, "that press closed VRChat's");
    assert_eq!(run(&mut b, t0, &[(1, 4000, 4100)], 4200), Open::QuickMenu(1), "and the next one opens both");
    assert_eq!(seen_at_press(1, 1000).open(), Open::Closed, "held: closed at the release");
    assert_eq!(seen_at_press(0, 150).open(), Open::QuickMenu(0), "the other hand's: it moves there");
    assert_eq!(seen_at_press(0, 1000).open(), Open::QuickMenu(1), "the other hand's, held: VRChat leaves it where it is");
}

/// Batch 1130 L, item 2: "Menu should be off" closes ours at once, and VRChat's state is taken anew so that nothing comes back wrongly: a look at the eye's
/// picture does not bring the Quick Menu's parts back before the next press, and with VRChat's Main Menu up (its log) the next press closes it and opens
/// nothing of ours, as VRChat does.
#[test]
fn menu_should_be_off_closes_ours_and_takes_vrchats_state_anew() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
    b.person_said_off(true);
    assert_eq!(b.open(), Open::Closed);
    b.seen_open(0);
    assert_eq!(b.open(), Open::Closed, "a look does not overrule the person");
    assert_eq!(run(&mut b, t0, &[(0, 1000, 1100)], 1200), Open::Closed, "VRChat's Main Menu was up: this press closes it, nothing of ours opens");
    assert_eq!(run(&mut b, t0, &[(0, 1400, 1500)], 1600), Open::QuickMenu(0));
    // With nothing up in VRChat, the next press opens the Quick Menu; a press under way is forgotten (its release opens nothing).
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 900)], 1000), Open::Wheel(1));
    b.step([false, true], at(t0, 1100));
    b.person_said_off(false);
    assert_eq!(b.step([false, false], at(t0, 1200)), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 1400, 1500)], 1600), Open::QuickMenu(1));
}

/// Batch 1235: N4N0's own menu, up unasked, goes at the press of either button, as VRChat's menus are left as they were taken; the two "should be on" leave it.
#[test]
fn a_feedback_button_puts_n4n0_s_own_menu_away() {
    use crate::mismatch::Kind;
    use crate::overlay::orbit::standalone::{Ask, Standalone};
    let head = crate::overlay::floating::space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    for (kind, goes) in [(Kind::MenuShouldBeOff, true), (Kind::WrongMenu, true), (Kind::WheelShouldBeOn, false), (Kind::QuickMenuShouldBeOn, false)] {
        let mut own = Standalone::default();
        assert!(!own_menu_said_off(kind, &mut own), "{kind:?}: not up, nothing of it to close");
        assert!(own.ask(Ask::Toggle, &head));
        assert_eq!(own_menu_said_off(kind, &mut own), goes, "{kind:?}");
        assert_eq!(own.is_open(), !goes, "{kind:?}");
    }
}

/// Batch 1130 L, item 3: "Wrong menu showing" shows the other of the two menus' parts on the same hand, and the next presses go on from there as VRChat's do;
/// over the Quick Menu's parts with VRChat's Main Menu up, ours go.
#[test]
fn wrong_menu_shows_the_other_menus_parts() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
    assert_eq!(b.person_said_wrong(false), Open::Wheel(1));
    assert_eq!(run(&mut b, t0, &[(1, 500, 600)], 700), Open::Closed, "a tap closes VRChat's wheel, and ours with it");
    assert_eq!(run(&mut b, t0, &[(0, 800, 1600)], 1700), Open::Wheel(0));
    assert_eq!(b.person_said_wrong(false), Open::QuickMenu(0));
    assert_eq!(b.person_said_wrong(true), Open::Closed, "VRChat's Main Menu: none of ours");
    assert!(b.main_menu());
    assert_eq!(b.person_said_wrong(false), Open::Closed, "nothing of ours: nothing to change");
}

/// Enzo: "when I open the camera, the wheel menu disappears".
#[test]
fn the_camera_opening_closes_the_wheel_and_keeps_the_quick_menu() {
    let t0 = Instant::now();
    let mut b = fresh(t0);
    assert_eq!(run(&mut b, t0, &[(1, 100, 900)], 1000), Open::Wheel(1));
    b.camera_opened();
    assert_eq!(b.open(), Open::Closed);
    assert_eq!(run(&mut b, t0, &[(1, 1100, 1200)], 1300), Open::QuickMenu(1), "and the next press is the Quick Menu's");
    // Batch 1206: VRChat keeps its Quick Menu up with its camera (Enzo's picture), and so do we.
    b.camera_opened();
    assert_eq!(b.open(), Open::QuickMenu(1), "the Quick Menu stays with the camera");
    b.walking();
    assert_eq!(b.open(), Open::Closed);
    b.step([false,true],t0+Duration::from_millis(1500));
    assert_eq!(b.step([false,true],t0+Duration::from_millis(2000)),Open::Wheel(1));
    b.camera_opened();
    assert_eq!(b.step([false,true],t0+Duration::from_millis(2100)),Open::Closed,"the held press must not reopen the wheel over the camera");
    assert_eq!(b.step([false,false],t0+Duration::from_millis(2200)),Open::Closed,"its release must not reopen a companion either");
}

/// As Enzo laid them.
#[test]
fn the_wheel_lies_flat_on_the_controller_and_the_wing_on_the_side_away_from_the_hand() {
    let wheel = Tune::default().wheel(1);
    assert!(space::axis(&wheel, 2)[1] > 0.99, "its face is the controller's top");
    assert!(space::axis(&wheel, 1)[2] < -0.99, "its first slice toward where it points");
    let wheel_left = Tune::default().wheel(0);
    assert!(space::axis(&wheel_left, 2)[1] > 0.99 && space::axis(&wheel_left, 1)[2] < -0.99, "the same on the other hand");
    let tile = |hand: usize, zone: Zone| quick_menu_places(hand).into_iter().find(|p| p.zone == zone).unwrap().rect;
    for zone in Zone::WING {
        assert!(tile(0, zone).left() > 0.0 && tile(1, zone).right() < 0.0, "{zone:?}");
        assert!((tile(0, zone).size() - tile(1, zone).size()).length() < 1e-3, "{zone:?}");
    }
    // The same order on both: it reads the same, on the other side.
    assert!(tile(1, Zone::WingWorlds).left() < tile(1, Zone::WingYouTube).left());
    // The sheet is not moved: it stays on the menu, whichever hand.
    assert!(quick_menu_places(1).iter().all(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek)));
}

#[test]
fn the_tune_file_changes_what_it_names_keeps_what_was_laid_and_only_that() {
    let tune: Tune = serde_json::from_str(r#"{ "wheel_tilt": 70.0, "align": true }"#).unwrap();
    assert_eq!(tune.wheel_tilt, 70.0);
    assert!(tune.align);
    assert_eq!(tune.qm_ahead, Tune::default().qm_ahead);
    let mut laid = tune;
    laid.qm_on[0] = Some(to_saved(&grip()));
    let back: Tune = serde_json::from_str(&serde_json::to_string(&laid).unwrap()).unwrap();
    assert_eq!(back, laid);
}

#[test]
fn a_laser_finds_the_nearest_panel_and_only_on_its_shape() {
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let plane = sheet_plane(&head, 1.0);
    let placed = zones::in_units(Zone::WheelPlaying);
    let quad = plane.quad(&placed, 0.0, 0.0);
    let quads = [(quad, placed)];
    let eyes = space::position(&head);
    let shoot = |uv: [f32; 2]| {
        let target = space::apply(&quad.transform, [(uv[0] - 0.5) * quad.width, (0.5 - uv[1]) * quad.height, 0.0]);
        laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true)
    };
    // Its middle is on it; of its rectangle's corners, one at least is off its arc.
    let anchor = placed.zone.ring().unwrap().anchor().to_pos2();
    let uv = (anchor - placed.rect.min) / placed.rect.size();
    assert!(shoot([uv.x, uv.y]).is_some());
    assert!([[0.02, 0.02], [0.98, 0.02], [0.02, 0.98], [0.98, 0.98]].iter().any(|c| shoot(*c).is_none()));
    assert!(shoot([1.2, 0.5]).is_none());
    // Whatever is nearer in front wins: the takeover over the panels.
    let front = zones::in_units(Zone::Takeover);
    let under = zones::in_units(Zone::WingPlaying);
    let back = zones::in_units(Zone::SheetBack);
    let quads = [(plane.quad(&under, 0.0, 0.0), under), (plane.quad(&back, 0.0, TAKEOVER_NEAR_M - 0.004), back), (plane.quad(&front, 0.0, TAKEOVER_NEAR_M), front)];
    let target = space::position(&quads[2].0.transform);
    assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(2));
    // In one plane, the page (the last) over its back: a tie is the page's, from either side of its middle.
    let page = sheet_place(Zone::Takeover);
    let back = sheet_place(Zone::SheetBack);
    let quads = [(plane.quad(&back, 0.0, near(Zone::SheetBack, true)), back), (plane.quad(&page, 0.0, near(Zone::Takeover, true)), page)];
    for at in [[0.1, 0.2], [0.5, 0.5], [0.9, 0.9]] {
        let target = space::apply(&quads[1].0.transform, [(at[0] - 0.5) * quads[1].0.width, (0.5 - at[1]) * quads[1].0.height, 0.0]);
        assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(1), "{at:?}");
    }
    // Its head is still its back's.
    let head = space::apply(&quads[0].0.transform, [0.0, quads[0].0.height / 2.0 - 0.01, 0.0]);
    assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(head, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(0));
}

/// Enzo, 2026-11-11 (F1): the pages were "in the face", 1.25 times VRChat's Quick Menu since Nov 10. On the hand the sheet is the Quick Menu's own size again, 704 of its
/// units (0.634 m at the calibrated unit), whichever hand and at every size setting; the wing's tiles keep their own scale; a sheet from the wheel is 0.70 m at 0.75 m.
#[test]
fn a_sheet_is_the_size_of_vrchat_s_quick_menu() {
    let tune = Tune::default();
    for hand in 0..2 {
        for size in OrbitSettings::VR_SIZES {
            let plane = quick_menu_plane(&grip(), hand, &tune, size);
            let page = plane.quad(&clear_of_sheet(sheet_place(Zone::Takeover), true), 0.0, near(Zone::Takeover, true));
            let back = plane.quad(&clear_of_sheet(sheet_place(Zone::SheetBack), true), 0.0, near(Zone::SheetBack, true));
            let menu = 704.0 * tune.qm_unit * size;
            assert!((page.width - menu).abs() < 1e-4 && (back.width - menu).abs() < 1e-4, "hand {hand} size {size}: page {} back {} menu {menu}", page.width, back.width);
            assert!((page.height - 396.0 * tune.qm_unit * size).abs() < 1e-4);
        }
    }
    assert!((tune.qm_unit * 704.0 - 0.6336).abs() < 1e-4, "the calibrated unit");
    assert_eq!(VR_SHEET_SCALE, 1.0);
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let alone = sheet_plane(&head, 1.0).quad(&sheet_place(Zone::Takeover), 0.0, near(Zone::Takeover, true));
    let degrees = 2.0 * (alone.width / 2.0 / SHEET_DISTANCE_M).atan().to_degrees();
    assert!((0.65..0.75).contains(&alone.width) && (45.0..55.0).contains(&degrees), "from the wheel: {} m, {degrees} degrees", alone.width);
}

/// Enzo's IMG6 (F25): the page floated 4 mm over its frame. The page, its back with its head and the way back to VRChat's menus lie in one plane, on the hand and
/// before the eyes alike, and SteamVR is given them as one picture: the page's pixels over the back's, in their place, with nothing between them at any angle.
#[test]
fn a_sheet_and_its_page_are_one_flat_picture() {
    let tune = Tune::default();
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    for plane in [quick_menu_plane(&grip(), 0, &tune, 1.0), quick_menu_plane(&grip(), 1, &tune, 1.2), sheet_plane(&head, 1.0)] {
        let quad = |zone| plane.quad(&clear_of_sheet(sheet_place(zone), true), 0.0, near(zone, true));
        let (page, back, peek) = (quad(Zone::Takeover), quad(Zone::SheetBack), quad(Zone::SheetPeek));
        let normal = space::axis(&back.transform, 2);
        for other in [page, peek] {
            assert!(space::dot(space::axis(&other.transform, 2), normal) > 0.99999);
            let apart = space::dot(space::sub(space::position(&other.transform), space::position(&back.transform)), normal);
            assert!(apart.abs() < 1e-5, "{apart} m off the back's plane");
        }
    }
    // The pictures: the page lies whole on the back's, 44 of its units (the head) down, of its width.
    let page = super::super::Panel::new(clear_of_sheet(sheet_place(Zone::Takeover), true), 2.0, 0, false);
    let back = super::super::Panel::new(clear_of_sheet(sheet_place(Zone::SheetBack), true), 2.0, 0, false);
    assert_eq!(page_row(&back, &page), Some(88));
    let (bw, bh) = (back.px[0], back.px[1]);
    let mut back_pixels = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..bh {
        for x in 0..bw {
            let i = ((y * bw + x) * 4) as usize;
            back_pixels[i..i + 4].copy_from_slice(&[10, 20, 30, 255]);
        }
    }
    let (pw, ph) = (page.px[0], page.px[1]);
    let mut page_pixels = vec![0u8; (pw * ph * 4) as usize];
    for (i, p) in page_pixels.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % pw, i as u32 / pw);
        // A hole through it, clear on the back too.
        let hole = (100..200).contains(&x) && (100..200).contains(&y);
        p.copy_from_slice(if hole { &[0, 0, 0, 0] } else { &[200, 100, 50, 255] });
        if hole {
            let j = (((y + 88) * bw + x) * 4) as usize;
            back_pixels[j..j + 4].copy_from_slice(&[0, 0, 0, 0]);
        }
    }
    let whole = compose_sheet(&back_pixels, back.px, &page_pixels, page.px, 88);
    let at = |x: u32, y: u32| &whole[((y * bw + x) * 4) as usize..((y * bw + x) * 4 + 4) as usize];
    assert_eq!(at(10, 10), &[10, 20, 30, 255], "its head");
    assert_eq!(at(10, 88 + 10), &[200, 100, 50, 255], "its page");
    assert_eq!(at(150, 88 + 150), &[0, 0, 0, 0], "its hole, through both");
    assert_eq!(at(10, bh - 2), &[10, 20, 30, 255], "its foot");
    // Changed a little later, only what changed moves, and the rest stays.
    let mut sheet = SheetPicture::default();
    sheet.back(&back_pixels, back.px, 88, [0, 0, bw, bh]);
    sheet.page(&page_pixels, page.px, 88, [0, 0, pw, ph]);
    sheet.changed = None;
    page_pixels[0..4].copy_from_slice(&[1, 2, 3, 255]);
    sheet.page(&page_pixels, page.px, 88, [0, 0, 1, 1]);
    assert_eq!(sheet.changed, Some([0, 88, 1, 89]));
    assert_eq!(&sheet.pixels[((88 * bw) * 4) as usize..((88 * bw) * 4 + 4) as usize], &[1, 2, 3, 255]);
    sheet.back(&back_pixels, back.px, 88, [0, 0, bw, 1]);
    assert_eq!(sheet.changed, Some([0, 0, bw, 89]), "one submission covers header and translated page damage");
    assert_eq!(&sheet.pixels[((88 * bw) * 4) as usize..((88 * bw) * 4 + 4) as usize], &[1, 2, 3, 255], "the page stays over a back painted again");
}
#[test]
fn composed_opaque_and_translucent_pixels_match_the_scalar_reference() {
    let under = [17, 33, 61, 255].repeat(256 * 3);
    let mut page = Vec::new();
    let mut expected = under.clone();
    for y in 0..2 {
        for alpha in 0..=255u32 {
            let over = [(93 * alpha / 255) as u8, (47 * alpha / 255) as u8, (211 * alpha / 255) as u8, alpha as u8];
            page.extend_from_slice(&over);
            let at = ((y + 1) * 256 + alpha as usize) * 4;
            for c in 0..4 { expected[at + c] = (over[c] as u32 + (under[at + c] as u32 * (255 - alpha) + 127) / 255).min(255) as u8; }
        }
    }
    assert_eq!(compose_sheet(&under, [256, 3], &page, [256, 2], 1), expected);
}

/// A camera's plane: its middle at `at`, its picture's right along `x`, its up along `y`, facing along `x` cross `y`.
fn camera_at(x: V3, y: V3, at: V3) -> Plane {
    Plane { frame: space::from_axes(x, y, space::cross(x, y), at), unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] }
}

#[test]
fn camera_tiles_remain_visible_from_the_back_without_moving_their_hull() {
    let camera = camera_at([1.,0.,0.], [0.,1.,0.], [0.,1.2,-0.6]);
    for zone in [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraQr] {
        let placed = zones::in_units(zone);
        let original = camera.camera_quad(&placed);
        for z in [-1.2, 0.] {
            let head = space::from_axes([1.,0.,0.], [0.,1.,0.], [0.,0.,1.], [0.,1.6,z]);
            let visible = camera.camera_quad_facing(&placed, &head);
            let toward = std::array::from_fn(|i| head.m[i][3] - visible.transform.m[i][3]);
            assert!(space::dot(space::axis(&visible.transform,2),toward)>0.);
            assert_eq!(space::apply(&visible.transform,[0.;3]), space::apply(&original.transform,[0.;3]));
            assert_eq!((visible.width,visible.height),(original.width,original.height));
            for (u,v) in [(-0.5,-0.5),(0.5,-0.5),(-0.5,0.5),(0.5,0.5)] {
                let corner = space::apply(&visible.transform,[u*visible.width,v*visible.height,0.]);
                let inverse = space::apply(&space::inverse(&original.transform),corner);
                assert!((inverse[0].abs()-visible.width/2.).abs()<1e-6);
                assert!((inverse[1].abs()-visible.height/2.).abs()<1e-6);
                assert!(inverse[2].abs()<1e-6);
            }
            if z < -0.6 {
                assert!(space::dot(space::axis(&original.transform,2),toward)<0.,"the old submitted quad is backface culled");
            }
        }
    }
}

/// Request 18: however large VRChat's panel is in the room (it opens as large as the avatar worn against its person makes it: measured 0.22 to 0.36 m
/// here) and however it is held, the camera's tools lie in its plane beside it, scaled with it, and none covers its picture or its row of buttons
/// (Take Photo, Timed, Camera Mode... and its arrow), on either side.
#[test]
fn the_camera_tools_stand_beside_the_panel_at_every_size() {
    let picture = egui::Rect::from_min_max(egui::pos2(-zones::CAMERA_HALF[0], -zones::CAMERA_HALF[1]), egui::pos2(zones::CAMERA_HALF[0], zones::CAMERA_HALF[1]));
    let held = [
        ("upright", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.4]),
        ("flat", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, -0.4]),
        ("tilted back", [1.0, 0.0, 0.0], [0.0, 0.6, -0.8], [0.0, 1.1, -0.4]),
        ("rolled", [0.94, 0.34, 0.0], [-0.34, 0.94, 0.0], [0.3, 1.2, -0.4]),
        ("as Enzo opened it", [0.9633582, -0.0, 0.26821783], [0.18101123, 0.7379398, -0.6501382], [-1.0868047, 0.8105331, -0.49716535]),
    ];
    for width in [0.22, 0.26, super::super::camera_reckon::PANEL_WIDTH_M, 0.32, 0.36] {
        let unit = width / camera_track::PANEL_SIZE[0];
        for (name, x, y, at) in held {
            let plane = Plane { frame: space::from_axes(x, y, space::cross(x, y), at), unit };
            let back = space::inverse(&plane.frame);
            for right in [false, true] {
                // VRChat's row of buttons under its picture and its arrow beyond it on the right, whichever side our tools are on.
                let row = egui::Rect::from_min_max(egui::pos2(-zones::VRCHAT_CAMERA_ROW[0], zones::CAMERA_HALF[1]), egui::pos2(zones::VRCHAT_CAMERA_ROW[1], zones::VRCHAT_CAMERA_ROW[2]));
                let mut places: Vec<Placed> = camera_places(right, orbiters_core::settings::CameraToolsOn::Camera);
                camera_column_out(&mut places, 10.0, right, false);
                for placed in places.iter().filter(|p| !matches!(p.zone, Zone::CameraScan | Zone::CameraGuide | Zone::CameraLineUp | Zone::CameraPattern | Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList | Zone::CameraShareDesk)) {
                    let quad = plane.camera_quad(placed);
                    assert!((quad.width - placed.rect.width() * unit).abs() < 1e-6 && (quad.height - placed.rect.height() * unit).abs() < 1e-6, "{name}: scales with the panel");
                    let corners: Vec<egui::Pos2> = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
                        .into_iter()
                        .map(|(u, v)| {
                            let local = space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]));
                            assert!(local[2].abs() < 1e-4, "{name}: {:?} out of the panel's plane", placed.zone);
                            egui::pos2(local[0] / unit, -local[1] / unit)
                        })
                        .collect();
                    let r = egui::Rect::from_points(&corners).shrink(0.01);
                    assert!(!r.intersects(picture), "{name}, {width} m, right {right}: {:?} covers the picture ({r:?})", placed.zone);
                    assert!(!r.intersects(row), "{name}, {width} m, right {right}: {:?} covers VRChat's row of buttons ({r:?})", placed.zone);
                }
            }
        }
    }
}

/// Batch 1129 J, Enzo's picture of 2026-11-29: VRChat's camera held tilted, our corners 43 mm under its picture and 12 mm to its right, the tiles
/// with them. Laid by the reckoning (the sandbox's fit, as on his headset: nothing had ever measured the avatar worn), taken by a hand at once,
/// then two still looks with both eyes while held, as the picture reader gives them: wherever the camera is held (level, tilted as in his
/// picture, rolled 90 degrees, upside down), in either hand, dropped in the room, and at a small and a large avatar's size, the corners land on
/// the corners of VRChat's picture within 3 of its units (about 2 mm), and no tile covers its picture or its row of buttons. Before this change
/// the looks were refused once a hand had taken the camera, and the corners stayed 45 mm off for as long as it was open (checked first here).
#[test]
fn the_camera_tools_land_on_vrchat_s_camera_however_it_is_held() {
    use super::super::camera_reckon::{moved_by, then, undone, Correcting, Fit, Reckon, Sighting, PANEL_WIDTH_M, SETTLE};
    fn posed(yaw: f32, pitch: f32, roll: f32, at: V3) -> Matrix34 {
        let (y, p, r) = (yaw.to_radians(), pitch.to_radians(), roll.to_radians());
        let ry = Matrix34 { m: [[y.cos(), 0.0, y.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-y.sin(), 0.0, y.cos(), 0.0]] };
        let rx = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, p.cos(), -p.sin(), 0.0], [0.0, p.sin(), p.cos(), 0.0]] };
        let rz = Matrix34 { m: [[r.cos(), -r.sin(), 0.0, 0.0], [r.sin(), r.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        then(&moved_by(at), &then(&ry, &then(&rx, &rz)))
    }
    // Where VRChat's panel was against the sandbox's fit on his picture, in its own frame (camera_reckon::HEADSET_NUDGE_M's second measure).
    const ENZO: V3 = [-0.0122, 0.0435, 0.0];
    let head = posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]);
    let wrist = posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]);
    // Where the hand that took it goes (relative to where it took it), whether it then lets go, and how wide VRChat's panel is.
    let cases: [(&str, usize, Matrix34, bool, f32); 8] = [
        ("level", 1, posed(0.0, 0.0, 0.0, [0.02, 0.03, 0.0]), false, PANEL_WIDTH_M),
        ("tilted as on his picture", 0, posed(10.0, -15.0, 6.4, [0.05, -0.04, 0.03]), false, PANEL_WIDTH_M),
        ("rolled 90 degrees", 1, posed(0.0, 0.0, 90.0, [0.0, 0.1, 0.0]), false, PANEL_WIDTH_M),
        ("upside down", 0, posed(0.0, 0.0, 180.0, [0.0, 0.05, 0.05]), false, PANEL_WIDTH_M),
        ("in the left hand, turned away", 0, posed(60.0, 20.0, -10.0, [-0.1, 0.0, -0.1]), false, PANEL_WIDTH_M),
        ("dropped in the room", 1, posed(-30.0, 10.0, 15.0, [0.2, -0.1, -0.2]), true, PANEL_WIDTH_M),
        ("a small avatar's", 1, posed(5.0, -5.0, 3.0, [0.0, 0.0, 0.0]), false, 0.22),
        ("a large avatar's", 0, posed(-5.0, 5.0, -3.0, [0.0, 0.0, 0.0]), false, 0.36),
    ];
    let picture_corners = [[-1.0f32, -1.0f32], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].map(|[x, y]| [x * (zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT), y * (zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT)]);
    let picture = egui::Rect::from_min_max(egui::pos2(-zones::CAMERA_HALF[0], -zones::CAMERA_HALF[1]), egui::pos2(zones::CAMERA_HALF[0], zones::CAMERA_HALF[1]));
    let row = egui::Rect::from_min_max(egui::pos2(-zones::VRCHAT_CAMERA_ROW[0], zones::CAMERA_HALF[1]), egui::pos2(zones::VRCHAT_CAMERA_ROW[1], zones::VRCHAT_CAMERA_ROW[2]));
    for (name, hand, moved, drop, width) in cases {
        // VRChat's panel where it opened, and how wide; ours laid by the sandbox's fit at the sandbox's width.
        let truth_open = then(&Fit::SANDBOX.opening(&head, &wrist), &moved_by(ENZO));
        let true_unit = width / camera_track::PANEL_SIZE[0];
        let mut reckon = Reckon::default();
        reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::SANDBOX);
        // The hand takes it 6 cm in front of its middle, and moves.
        let grip = then(&truth_open, &posed(0.0, 0.0, 0.0, [0.0, -0.02, 0.06]));
        let mut hands = [None; 2];
        hands[hand] = Some(grip);
        reckon.step(hands, [false; 2], [false; 2]);
        let mut grips = [false; 2];
        grips[hand] = true;
        assert_eq!(reckon.step(hands, grips, [false; 2]).1.taken, Some(hand), "{name}");
        let now_hand = then(&grip, &moved);
        hands[hand] = Some(now_hand);
        let truth = then(&now_hand, &then(&undone(&grip), &truth_open));
        reckon.step(hands, grips, [false; 2]);
        if drop {
            assert_eq!(reckon.step(hands, [false; 2], [false; 2]).1.let_go, Some(hand), "{name}");
            hands[hand] = Some(posed(0.0, 0.0, 0.0, [0.0, 1.0, 0.0]));
        }
        let lay = |reckon: &Reckon, hands: [Option<Matrix34>; 2], right: bool| -> Vec<(Zone, Vec<egui::Pos2>)> {
            let mut r = *reckon;
            let (frame, _) = r.step(hands, if drop { [false; 2] } else { grips }, [false; 2]);
            let plane = Plane { frame: frame.unwrap(), unit: r.unit() };
            let back = space::inverse(&truth);
            let mut places: Vec<Placed> = camera_places(right, orbiters_core::settings::CameraToolsOn::Camera);
            camera_column_out(&mut places, 10.0, right, false);
            places
                .iter()
                .filter(|p| !matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList | Zone::CameraShareDesk))
                .map(|placed| {
                    let quad = plane.camera_quad(placed);
                    let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(u, v)| {
                        // Into VRChat's own panel, in its own units (y down).
                        let local = space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]));
                        assert!(local[2].abs() < 0.002, "{name}: {:?} off VRChat's plane by {:.1} mm", placed.zone, local[2] * 1000.0);
                        egui::pos2(local[0] / true_unit, -local[1] / true_unit)
                    });
                    (placed.zone, corners.to_vec())
                })
                .collect()
        };
        let corners_off = |laid: &[(Zone, Vec<egui::Pos2>)]| -> f32 {
            let scan = &laid.iter().find(|(z, _)| *z == Zone::CameraScan).unwrap().1;
            // Each corner of VRChat's picture to the nearest of ours (the quad's corners come in its own order).
            picture_corners.iter().map(|c| scan.iter().map(|p| (p.x - c[0]).hypot(p.y - c[1])).fold(f32::MAX, f32::min)).fold(0.0, f32::max)
        };
        // As it was: the corners well off VRChat's picture, however it is held.
        assert!(corners_off(&lay(&reckon, hands, false)) > 50.0, "{name}: the defect reproduces ({:.0} units)", corners_off(&lay(&reckon, hands, false)));
        // Two still looks with both eyes, as the picture reader gives them (the second 2 mm off, its noise), after the hand settled.
        let at = std::time::Instant::now() + SETTLE + Duration::from_millis(100);
        let mut correcting = Correcting::default();
        let seen = |frame: Matrix34| Sighting { at, frame, width_m: width, hands, still: true };
        assert_eq!(correcting.sighting(&mut reckon, &seen(truth)), Ok(None), "{name}");
        assert!(correcting.sighting(&mut reckon, &seen(then(&truth, &moved_by([0.0, 0.002, 0.0])))).unwrap().is_some(), "{name}: corrected");
        for right in [false, true] {
            let laid = lay(&reckon, hands, right);
            assert!(corners_off(&laid) <= 3.0, "{name}, right {right}: the corners {:.1} units off VRChat's picture", corners_off(&laid));
            for (zone, corners) in laid.iter().filter(|(z, _)| !matches!(z, Zone::CameraScan | Zone::CameraGuide | Zone::CameraLineUp | Zone::CameraPattern)) {
                let r = egui::Rect::from_points(corners).shrink(0.01);
                assert!(!r.intersects(picture), "{name}, right {right}: {zone:?} covers VRChat's picture ({r:?})");
                assert!(!r.intersects(row), "{name}, right {right}: {zone:?} covers VRChat's row of buttons ({r:?})");
            }
        }
    }
}

/// Lining up by hand: the press on the corners decides what is dragged.
#[test]
fn a_press_near_a_corner_resizes_and_elsewhere_moves() {
    let corner = [zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT, zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT];
    assert_eq!(line_up_corner([corner[0] - 10.0, corner[1] - 5.0]), Some([-corner[0], -corner[1]]), "the bottom right corner: the top left stays");
    assert_eq!(line_up_corner([-corner[0] + 3.0, corner[1]]), Some([corner[0], -corner[1]]));
    assert_eq!(line_up_corner([0.0, 0.0]), None, "the middle moves them all");
    assert_eq!(line_up_corner([0.0, corner[1]]), None, "the middle of an edge too");
}

/// While the camera is held, a look is compared with the hand where it was then only if it was still: a hand that moved within the last
/// 120 ms is not.
#[test]
fn a_hand_is_still_when_its_last_poses_agree() {
    let now = Instant::now();
    let at = |x: f32| Some(space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.2, -0.3]));
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let kept = |xs: &[(u64, f32)]| xs.iter().map(|(ms, x)| (now + Duration::from_millis(*ms), head, [None, at(*x)])).collect::<std::collections::VecDeque<_>>();
    let still = kept(&[(0, 0.0), (40, 0.002), (80, 0.004), (120, 0.005)]);
    assert!(hand_still(&still, now + Duration::from_millis(120), 1));
    let moving = kept(&[(0, 0.0), (40, 0.01), (80, 0.02), (120, 0.03)]);
    assert!(!hand_still(&moving, now + Duration::from_millis(120), 1));
    assert!(!hand_still(&still, now + Duration::from_millis(120), 0), "the other hand: not tracked, not known still");
    assert!(!hand_still(&kept(&[(0, 0.0)]), now, 1), "one pose says nothing of a move");
}

/// Request 18's measuring, without its wait since batch 1227 (the owner: instantaneous): the tools show from the opening's first frame at
/// the best estimate, and the picture is still read to lay them right (a correction glides, see
/// `an_opening_shows_the_tools_at_once_and_the_marks_glide_them_on`); a hand taking the panel ends the measuring.
#[test]
fn the_camera_tools_show_at_once_and_the_panel_is_still_measured() {
    let now = Instant::now();
    let fresh = Measuring { opened: Some(now), wrist: Some(space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0])), ..Default::default() };
    assert!(fresh.looking() && fresh.shown(false, false), "shown at the best estimate, still read");
    assert!(fresh.shown(true, false), "taken by a hand: shown where it goes");
    assert!(fresh.shown(false, true), "the picture cannot be read: shown at the guess");
    assert!(Measuring { kept: true, ..fresh.clone() }.shown(false, false), "a fit kept from an earlier opening: at once");
    let measured = Measuring { measured: true, ..fresh.clone() };
    assert!(measured.shown(false, false) && !measured.looking());
    let waited = Measuring { opened: now.checked_sub(MEASURE_FOR), ..fresh.clone() };
    assert!(waited.shown(false, false) && waited.looking(), "shown at the guess, still read to lay it right");
    let done = Measuring { opened: now.checked_sub(LOOK_FOR), ..fresh };
    assert!(!done.looking(), "the picture is read a few seconds at most");
}

/// Batch 1235, row 31: on an avatar without N4N0's marks the tools opened spread over VRChat's panel and stayed so for 19 s, at a kept fit that
/// was 107 mm off. They wait for the eyes' picture to say where the panel is, half a second at most, and the slow outline reader looks only when
/// that said nothing.
#[test]
fn without_marks_the_tools_wait_for_the_picture_to_show_the_panel() {
    let now = Instant::now();
    let ms = Duration::from_millis;
    let opened = Measuring { opened: Some(now), kept: true, awaiting_spot: true, ..Default::default() };
    assert!(!opened.shown_at(now, false, false) && !opened.shown_at(now + ms(400), false, false), "not at a fit nothing checked");
    assert!(!opened.looking());
    assert!(opened.shown_at(now + super::super::panel_spot::WAIT, false, false), "no panel seen: shown at the best estimate");
    assert!(opened.shown_at(now + ms(50), true, false), "a hand took it: shown where it goes");
    let mut seen = opened.clone();
    seen.outline_placed();
    assert!(seen.shown_at(now + ms(90), false, false) && !seen.looking());
    let none = Measuring { awaiting_spot: false, ..opened };
    assert!(none.shown_at(now + ms(90), false, false) && none.looking(), "the eyes cannot be read: as before");
}

/// Enzo (F17): the page a code opened lies over the camera's top edge and never in front of the camera: in its plane over a camera held upright, stood up over
/// one lying flat, and over one tilted back.
#[test]
fn the_page_from_a_code_stands_on_the_camera_s_top_edge() {
    let held = [
        ("upright", camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.4])),
        ("flat", camera_at([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, -0.4])),
        ("tilted back", camera_at([1.0, 0.0, 0.0], [0.0, 0.6, -0.8], [0.0, 1.1, -0.4])),
        ("rolled", camera_at([0.94, 0.34, 0.0], [-0.34, 0.94, 0.0], [0.0, 1.2, -0.4])),
    ];
    for (name, camera) in held {
        let top = camera_top_plane(&camera);
        let edge = zones::CAMERA_HALF[1] * camera.unit;
        let to_camera = space::inverse(&camera.frame);
        for zone in [Zone::CameraWebBar, Zone::CameraWeb] {
            let quad = top.quad(&on_camera_top(zones::in_units(zone)), 0.0, NEAR_M);
            for (u, v) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
                let corner = space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]);
                let local = space::apply(&to_camera, corner);
                assert!(local[1] >= edge - 0.005, "{name}: {zone:?} reaches over the camera ({local:?})");
                // Over the camera's top edge where it is, however the camera is rolled.
                let edge_under = space::apply(&camera.frame, [local[0], edge, 0.0])[1];
                assert!(corner[1] >= edge_under - 0.005, "{name}: {zone:?} hangs below the camera's top edge");
            }
        }
        let (page_up, camera_up) = (space::axis(&top.frame, 1), space::axis(&camera.frame, 1));
        match name {
            "upright" | "rolled" => assert!(space::dot(page_up, camera_up) > 0.999, "{name}: in the camera's own plane"),
            _ => assert!(page_up[1] > 0.95, "{name}: stood up ({page_up:?})"),
        }
        assert!(space::axis(&top.frame, 2)[2] > 0.5, "{name}: it faces the person");
    }
}

/// Batch 1206 (Enzo: "the buttons all have independent spring effects like the quick menu tiles by default"): each of the cluster's
/// buttons follows on its own spring, what marks VRChat's picture stays rigid, and a laser presses a button where it is seen, mid-motion.
#[test]
fn the_camera_s_buttons_spring_on_their_own_and_are_pressed_where_seen() {
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let camera = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
    let moved = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.03, 1.2, -0.6]);
    let dt = 1.0 / 90.0;
    let mut jelly = HashMap::new();
    // Rigid: the caption, the corners, the count; and every part when springs are off.
    for zone in [Zone::CameraCaption, Zone::CameraScan, Zone::CameraCount, Zone::CameraWeb] {
        let placed = zones::in_units(zone);
        assert!(matches!(camera_placing(zone, &placed, &camera_part_quad(&placed, &camera, None, &head, None), true, camera.unit, &mut jelly, &mut HashMap::new(), 0.0, dt, Aimed::default(), true, None), Placing::Room), "{zone:?}");
    }
    let people = zones::in_units(Zone::CameraPeople);
    assert!(matches!(camera_placing(Zone::CameraPeople, &people, &camera_part_quad(&people, &camera, None, &head, None), false, camera.unit, &mut jelly, &mut HashMap::new(), 0.0, dt, Aimed::default(), true, None), Placing::Room));
    // Springy: each cluster button starts where it goes, then lags behind a jump of the camera, each by its own amount.
    let mut lags = Vec::new();
    let mut seen = Vec::new();
    for zone in Zone::CAMERA.into_iter().filter(|z| z.in_camera_cluster()) {
        let placed = zones::in_units(zone);
        let still = camera_part_quad(&placed, &camera, None, &head, None);
        let Placing::At(first) = camera_placing(zone, &placed, &still, true, camera.unit, &mut jelly, &mut HashMap::new(), 1.0, dt, Aimed::default(), true, None) else { panic!("{zone:?} has no spring") };
        assert!(space::length(space::sub(space::position(&first), space::position(&still.transform))) < 1e-4, "{zone:?} starts where it goes");
        let target = camera_part_quad(&placed, &moved, None, &head, None);
        let mut place = Placing::Room;
        for frame in 1..=3 {
            place = camera_placing(zone, &placed, &target, true, camera.unit, &mut jelly, &mut HashMap::new(), 1.0 + frame as f32 * dt, dt, Aimed::default(), true, None);
        }
        let Placing::At(at) = place else { panic!("{zone:?}") };
        let lag = space::length(space::sub(space::position(&target.transform), space::position(&at)));
        assert!(lag > 0.005 && lag < 0.03, "{zone:?} lags behind the move ({lag} m)");
        lags.push(lag);
        seen.push((zone, placed, target, place));
    }
    assert!(lags.windows(2).any(|w| (w[0] - w[1]).abs() > 1e-5), "each button has its own spring: {lags:?}");
    // The laser finds each where it is seen, not where it is going.
    let quads: Vec<(Quad, Placed)> = seen.iter().map(|(_, placed, target, place)| (seen_at(*target, place, true), *placed)).collect();
    let eyes = space::position(&head);
    for (i, (zone, _, target, place)) in seen.iter().enumerate() {
        let Placing::At(at) = place else { unreachable!() };
        let toward = |p: V3| space::unit(space::sub(p, eyes)).unwrap();
        let hit = laser_on(&quads, eyes, toward(space::position(at)), |_,_,_| true).unwrap_or_else(|| panic!("{zone:?} is not found where it is seen"));
        assert_eq!(hit.0, i, "{zone:?}: the laser at it found {:?}", seen[hit.0].0);
        let _ = target;
    }
    // A turn round to face the eyes from behind the camera puts it there at once, never edge-on.
    let behind = camera_at([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
    let back_head = space::from_axes([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.6, -1.2]);
    let target = camera_part_quad(&people, &behind, None, &back_head, None);
    let Placing::At(at) = camera_placing(Zone::CameraPeople, &people, &target, true, camera.unit, &mut jelly, &mut HashMap::new(), 2.0, dt, Aimed::default(), true, None) else { panic!() };
    assert!(space::dot(space::axis(&at, 2), space::axis(&target.transform, 2)) > 0.99);
}

/// Batch 1207: a button that swims under the laser is a bad button. Aimed at, the cluster's springs let go of their trail within
/// FIRM_IN_S and the buttons ride the camera rigidly; the laser gone, they are springs again, and neither change jumps.
/// Batch 1207: over VRChat's panel no part of the cluster sinks onto it, however its spring trails as the camera drops; above a hand
/// nothing is held back, and a part higher on its spring is left as it is.
#[test]
fn the_cluster_never_sinks_onto_the_panel() {
    let places = camera_places(false, orbiters_core::settings::CameraToolsOn::Camera);
    let unit = super::super::camera_reckon::PANEL_WIDTH_M / camera_track::PANEL_SIZE[0];
    let dt = 1.0 / 90.0;
    for zone in [Zone::CameraQr, Zone::CameraLeftHand, Zone::CameraReposition, Zone::CameraRightHand, Zone::CameraTranslate, Zone::CameraLength] {
        let placed = places.iter().find(|p| p.zone == zone).copied().expect("laid over the camera");
        let clear = (-zones::CAMERA_HALF[1] - placed.rect.bottom()) * unit;
        assert!(clear >= zones::CAMERA_CLUSTER_GAP * unit - 1e-6, "{zone:?} clears the panel by {clear} m");
        let at = |y: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, y, -0.4]);
        let quad = |y: f32| Quad { transform: at(y), width: 0.05, height: 0.05 };
        let mut jelly = HashMap::new();
        let (mut y, mut lowest) = (1.2, 0.0_f32);
        // The camera raised at 1.5 m/s, then stopped: on its spring the part trails under its place, towards the panel.
        for frame in 0..90 {
            y += if frame < 45 { 1.5 * dt } else { 0.0 };
            let Placing::At(pose) = camera_placing(zone, &placed, &quad(y), true, unit, &mut jelly, &mut HashMap::new(), frame as f32 * dt, dt, Aimed::default(), true, None) else { panic!("{zone:?} placed") };
            lowest = lowest.max(y - space::position(&pose)[1]);
        }
        assert!(lowest <= clear + 1e-4, "{zone:?} sank {lowest} m under its place, {clear} m clear of the panel");
        // Held 2 cm lower than its clearance: lifted to it; held high: as it is.
        let low = space::offset(&at(1.2), [0.0, -(clear + 0.02), 0.0]);
        let lifted = above_the_panel(&low, &at(1.2), &placed, unit);
        assert!((1.2 - space::position(&lifted)[1] - clear).abs() < 1e-5);
        let high = space::offset(&at(1.2), [0.0, 0.03, 0.0]);
        assert_eq!(above_the_panel(&high, &at(1.2), &placed, unit), high);
    }
}

/// Batch 1235, the sandbox: a hand no higher than the camera points VRChat's laser flat over it. A button rises 8 mm to meet the laser: read where it
/// had risen to, a small one lost the laser again at once, and a large one before it, once lit, kept a laser that had gone on to the small one. Read
/// where it lies unraised, a button is hit where it was aimed at, whichever way the laser came.
#[test]
fn a_button_that_rises_keeps_the_laser_and_covers_no_other() {
    let at = |p: V3| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p);
    let raised = |q: &Quad| Quad { transform: space::offset(&q.transform, [0.0, 0.0, LIFT_M]), ..*q };
    let small = Quad { transform: at([0.0, 1.3, -0.4]), width: 0.022, height: 0.022 };
    let large = Quad { transform: at([0.0, 1.27, -0.4]), width: 0.030, height: 0.030 };
    for degrees in [60.0_f32, 70.0, 80.0, 84.0] {
        let (s, c) = degrees.to_radians().sin_cos();
        let aim = [0.0, s, -c];
        let from = space::sub(space::position(&small.transform), space::scale(aim, 0.3));
        assert!(small.hit(from, aim, 0.0).is_some() && large.hit(from, aim, 0.0).is_none(), "{degrees}: at rest");
        assert!(raised(&small).hit(from, aim, 0.0).is_none(), "{degrees}: where it rose to, the laser misses it");
        let read = unraised(raised(&small), &small).hit(from, aim, 0.0).expect("taken");
        assert!((read.uv[0] - 0.5).abs() < 1e-3 && (read.uv[1] - 0.5).abs() < 1e-3, "{degrees}: {:?}", read.uv);
        assert!(unraised(raised(&large), &large).hit(from, aim, 0.0).is_none(), "{degrees}: the large one is still lit from before");
    }
    // Followed with a lag, only what it rose by is taken back: what else it is off by stays, and one behind its place is not brought forward.
    let lags = Quad { transform: space::offset(&small.transform, [0.01, 0.0, 0.003]), ..small };
    assert_eq!(space::position(&unraised(lags, &small).transform), [0.01, 1.3, -0.4]);
    let behind = Quad { transform: space::offset(&small.transform, [0.0, 0.0, -0.004]), ..small };
    assert_eq!(unraised(behind, &small), behind);
}

/// Batch 1207: a frame whose pose read is inactive keeps the hand's last good laser for LASER_HOLD, with its age, so a press made then is
/// pressed where the laser was and not left to VRChat; past that the hand has no laser; a read that failed whole keeps both as they were.
#[test]
fn a_frame_without_a_laser_keeps_the_last_good_one_a_moment() {
    let t0 = Instant::now();
    let at = |x: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.3, -0.2]);
    let hands = [Some((1, at(0.))), Some((2, at(0.)))];
    let mut hold = LaserHold::default();
    let first = hold.step(Some([None, Some(at(0.1))]), hands, t0);
    assert_eq!(first[1].map(|(m, age)| (m, age)), Some((at(0.1), Duration::ZERO)));
    assert!(first[0].is_none(), "a hand never read has none");
    // The trigger's edge falls in a frame whose pose read is inactive: the last good laser, 11 ms old.
    let edge = hold.step(Some([None, None]), hands, t0 + Duration::from_millis(11));
    assert_eq!(edge[1], Some((at(0.1), Duration::from_millis(11))));
    // A good read takes over at once.
    let back = hold.step(Some([None, Some(at(0.2))]), hands, t0 + Duration::from_millis(22));
    assert_eq!(back[1], Some((at(0.2), Duration::ZERO)));
    // Gone longer than LASER_HOLD: no laser.
    let gone = hold.step(Some([None, None]), hands, t0 + Duration::from_millis(22) + LASER_HOLD + Duration::from_millis(1));
    assert!(gone[1].is_none());
    // A failed read of the entire action set expires too.
    let mut kept = LaserHold::default();
    kept.step(Some([Some(at(0.0)), None]), hands, t0);
    assert_eq!(kept.step(None, hands, t0 + Duration::from_secs(1))[0].map(|(m, _)| m), None);
}

#[test]
fn aimed_at_the_cluster_s_buttons_hold_still_on_the_camera() {
    let dt = 1.0 / 90.0;
    let at = |x: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.2, -0.4]);
    let mut aim = Aimed::default();
    let mut jelly = Jelly::at(&at(0.0));
    // The camera carried at 1 m/s: on its spring the button trails.
    let mut x = 0.0;
    let mut last = space::position(&jelly.hold(&at(x), aim.firm));
    let mut trail = 0.0_f32;
    for _ in 0..45 {
        x += dt;
        jelly.step(&at(x), 1.0, 0.0, dt);
        let now = space::position(&jelly.hold(&at(x), aim.firm));
        trail = trail.max(x - now[0]);
        last = now;
    }
    assert!(trail > 0.01, "on its spring it trails ({trail} m)");
    // A laser comes onto the cluster: within FIRM_IN_S it is on its place, without a jump on the way.
    let mut frames = 0;
    while aim.firm < 1.0 {
        aim.step(true, Some(Zone::CameraWorld), dt);
        x += dt;
        jelly.step(&at(x), 1.0, 0.0, dt);
        let now = space::position(&jelly.hold(&at(x), aim.firm));
        assert!(space::length(space::sub(now, last)) < 0.025, "no jump: {:?} -> {:?}", last, now);
        last = now;
        frames += 1;
    }
    assert!(frames as f32 * dt <= FIRM_IN_S + dt, "held within FIRM_IN_S ({frames} frames)");
    for _ in 0..30 {
        x += dt;
        jelly.step(&at(x), 1.0, 0.0, dt);
        let now = jelly.hold(&at(x), aim.firm);
        assert!((space::position(&now)[0] - x).abs() < 1e-5, "rigid on the camera while aimed");
        last = space::position(&now);
    }
    assert_eq!(aim.lifted, Some(Zone::CameraWorld));
    // The laser leaves: springs again, eased, no jump.
    for _ in 0..60 {
        aim.step(false, None, dt);
        x += dt;
        jelly.step(&at(x), 1.0, 0.0, dt);
        let now = space::position(&jelly.hold(&at(x), aim.firm));
        assert!(space::length(space::sub(now, last)) < 0.025, "no jump letting go");
        last = now;
    }
    assert_eq!(aim.firm, 0.0);
    assert!(x - last[0] > 0.005, "a spring again: it trails");
}

/// The flight recorder keeps a session (sandbox 2026-12-06): written once a second, the parts line (~1.8 KB with the cluster's 18 parts)
/// was 82 % of `vr-test.log`, which then rotated every ~9 minutes with the camera open, and only one old log is kept. Outside the sandbox an
/// hour with the camera open (a landing a minute on top) stays under a quarter of the log.
/// Batch 1227 replaces batch 1213's wait. The owner (2026-12-11, nightly.48): "when spawning the camera the overlay position is a bit off
/// right out of the gate", and this batch: instantaneous. Both wishes: the tools show on the opening's first frame (marks awaited or not,
/// a fit kept or not), and the first reading of the marks corrects them to the marks' place without a visible jump: under a pixel at the
/// eye at once, else a glide whose every vsync's step stays within [`CORRECT_RATE_RAD_S`], ending on the marks' place (within the 3 mrad
/// pass line). His nightly.48 openings with a kept fit were 17 to 35 mm and about 5° off: glides of about 0.2 to 0.4 s.
#[test]
fn an_opening_shows_the_tools_at_once_and_the_marks_glide_them_on() {
    use super::super::camera_reckon::{then, undone};
    use super::super::camera_reposition::{correction_glide, eased, seen_mrad, AFTER_RELEASE, AT_ONCE_MRAD, CORRECT_MAX, CORRECT_RATE_RAD_S};
    let t = Instant::now();
    let ms = Duration::from_millis;
    for (what, m) in [
        ("marks awaited, fit kept", Measuring { opened: Some(t), kept: true, awaiting_marks: true, ..Default::default() }),
        ("marks awaited, no fit", Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() }),
        ("no marks, no fit", Measuring { opened: Some(t), ..Default::default() }),
    ] {
        assert!(m.shown_at(t, false, false), "{what}: shown on the first frame");
    }
    // The marks are still read for the opening, for its window.
    let marks = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
    assert!(marks.reading_marks(t + ms(300)) && marks.spawn_window(t + ms(300)) && !marks.spawn_window(t + AFTER_RELEASE));
    // Under a pixel: at once.
    assert_eq!(correction_glide(AT_ONCE_MRAD * 0.9), None);
    // The marks' place, and the first frame's guess off by his nightly.48 errors (and a small one), seen from half a metre.
    let after = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.2, -0.5]);
    let eye_m = 0.5;
    for (off_m, deg) in [(0.017_f32, 5.0_f32), (0.035, 5.0), (0.004, 0.5)] {
        let (s, c) = deg.to_radians().sin_cos();
        let before = space::from_axes([c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0], [off_m, 1.2, -0.5]);
        let seen = seen_mrad(&before, &after, eye_m);
        let over = correction_glide(seen).expect("seen moving");
        let back = then(&undone(&after), &before);
        let vsync = 1.0 / 90.0;
        let steps = (over.as_secs_f32() / vsync).ceil() as usize;
        let mut last = before;
        let mut largest = 0.0_f32;
        for k in 1..=steps {
            let left = (1.0 - k as f32 * vsync / over.as_secs_f32()).max(0.0);
            let now_at = eased(&after, &back, left);
            largest = largest.max(seen_mrad(&last, &now_at, eye_m));
            last = now_at;
        }
        assert!(seen_mrad(&last, &after, eye_m) <= 3.0, "{off_m} m {deg}°: ends on the marks' place");
        if over < CORRECT_MAX {
            assert!(largest <= CORRECT_RATE_RAD_S * 1000.0 * vsync * 1.05, "{off_m} m {deg}°: a step of {largest} mrad in a vsync ({seen} mrad over {over:?})");
        }
        assert!(over <= ms(400) || off_m > 0.03, "{off_m} m {deg}°: {over:?}");
    }
}

/// CT3 (review of the camera and overlay tools, batch 1214): with N4N0's marks awaited at an opening, VRChat's outline does not end the wait nor count as
/// the marks; its correction is there for the timeout. Orderings: outline first then marks, timeout first, and VRChat's answer that the avatar has
/// the marks coming after the opening (the rest of the opening read by them, once, the tools shown staying shown).
#[test]
fn the_outline_does_not_stand_for_n4n0_s_marks_at_an_opening() {
    use super::super::camera_reposition::AFTER_RELEASE;
    use super::PlacedBy;
    let t = Instant::now();
    let ms = Duration::from_millis;
    // Outline first: still waiting for the marks, still reading them.
    let mut m = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
    m.outline_placed();
    assert!(!m.measured && m.placed_by == Some(PlacedBy::Outline));
    assert!(m.shown_at(t + ms(300), false, false), "shown from the first frame (batch 1227)");
    assert!(m.reading_marks(t + ms(300)) && m.spawn_window(t + ms(300)), "the marks still read");
    // Then the marks: placed by them.
    m.marks_placed();
    assert!(m.shown_at(t + ms(400), false, false) && m.placed_by == Some(PlacedBy::Marks));
    // An outline after the marks says nothing more.
    m.outline_placed();
    assert_eq!(m.placed_by, Some(PlacedBy::Marks));
    // Nothing read by the end of the marks' window: placed by nothing read, shown all along.
    let timeout = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
    assert!(timeout.shown_at(t + SPAWN_MARKS_FOR, false, false) && timeout.placed_by.is_none() && !timeout.reading_marks(t + SPAWN_MARKS_FOR));
    // Without the marks awaited, the outline places as before.
    let mut plain = Measuring { opened: Some(t), ..Default::default() };
    plain.outline_placed();
    assert!(plain.measured && plain.shown_at(t + ms(10), false, false));
    // The marks said late, 500 ms after the opening, the outline having placed it: read for the rest of the opening's window.
    let mut late = Measuring { opened: Some(t), ..Default::default() };
    late.outline_placed();
    late.shown_once = true;
    assert!(late.marks_answered_late(t + ms(500)), "armed");
    assert!(late.reading_marks(t + ms(600)) && late.spawn_window(t + ms(2900)) && !late.spawn_window(t + AFTER_RELEASE));
    assert!(late.shown_at(t + ms(600), false, false), "the tools shown stay shown");
    assert!(!late.marks_answered_late(t + ms(700)), "once");
    // Too late, or the marks already placed it: nothing armed.
    let mut after = Measuring { opened: Some(t), ..Default::default() };
    assert!(!after.marks_answered_late(t + AFTER_RELEASE));
    let mut placed = Measuring { opened: Some(t), ..Default::default() };
    placed.marks_placed();
    assert!(!placed.marks_answered_late(t + ms(500)));
}

/// CT1 (review of the camera and overlay tools, batch 1214): what a pause leaves and what its return reads. The marks are withdrawn once when they were
/// asked for; at the return with the marks readable the panel is read again as at an opening (the tools show at once since batch 1227, the reading
/// glides them on); without them nothing changes.
#[test]
fn a_pause_withdraws_the_marks_and_its_return_reads_the_panel_again() {
    use super::{camera_marks_withdrawn, PlacedBy};
    let asked = OrbitStatus { camera_marks: true, camera_note: Some("n".into()), ..Default::default() };
    let told = camera_marks_withdrawn(Some(&asked)).expect("withdrawn");
    assert!(!told.camera_marks && told.camera_note.as_deref() == Some("n"), "only the marks change");
    assert_eq!(camera_marks_withdrawn(Some(&told)), None, "once");
    assert_eq!(camera_marks_withdrawn(None), None);
    let t = Instant::now();
    let back = t + Duration::from_secs(20);
    let shown = Measuring { opened: Some(t), awaiting_marks: true, kept: true, avatar: Some("avtr_x".into()), shown_once: true, measured: true, placed_by: Some(PlacedBy::Marks), ..Default::default() };
    let again = shown.resumed(back, true);
    assert!(again.reading_marks(back + Duration::from_millis(100)) && again.spawn_window(back + Duration::from_millis(100)), "read again at the return");
    assert!(again.shown_at(back, false, false) && again.shown_at(back + SPAWN_MARKS_FOR, false, false), "shown from the return's first frame");
    assert!(again.kept && again.avatar.as_deref() == Some("avtr_x"), "the opening's own facts kept");
    let plain = shown.resumed(back, false);
    assert!(plain.shown_at(back, false, false) && !plain.reading_marks(back), "without the marks: as it was");
}

/// CT1 follow-up (live check 2, batch 1214): back from a pause with the copy already on the marks (put before the pause), the marks
/// confirming it place the tools, by the marks, and said to be at the fit's place (shown from the return's first frame since batch 1227).
#[test]
fn a_return_after_a_pause_is_placed_by_the_marks_that_confirm_it() {
    use super::{marks_confirmed, PlacedBy};
    let t = Instant::now();
    let back = t + Duration::from_secs(25);
    let shown = Measuring { opened: Some(t), awaiting_marks: true, shown_once: true, measured: true, placed_by: Some(PlacedBy::Marks), ..Default::default() };
    let mut resync = crate::overlay::orbit::camera_reckon::Resync::default();
    resync.repositioned();
    assert!(resync.on_marks(), "the copy was put on the marks before the pause");
    let mut again = shown.resumed(back, true);
    let confirmed = back + Duration::from_millis(330);
    assert!(again.shown_at(back, false, false), "the return shows at once (batch 1227)");
    marks_confirmed(&mut again, &mut resync);
    assert!(again.shown_at(confirmed, false, false) && !again.reading_marks(confirmed), "still shown, and done reading when the marks confirm");
    assert_eq!(again.placed_by, Some(PlacedBy::Marks));
    // A first confirmation at a fresh opening is still a placing too, and the copy is then on the marks.
    let mut fresh = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
    let mut new_resync = crate::overlay::orbit::camera_reckon::Resync::default();
    marks_confirmed(&mut fresh, &mut new_resync);
    assert!(new_resync.on_marks() && fresh.placed_by == Some(PlacedBy::Marks));
}

/// CT2 (review of the camera and overlay tools, batch 1214): a grip is verified by the marks whether or not the tools show (before their first showing at
/// an opening, or with the wheel up).
#[test]
fn a_grip_before_the_tools_show_is_verified_and_an_empty_hand_carries_nothing() {
    use super::grips_verified;
    // The rule: Reposition on grab on, marks not said missing, the eyes readable; nothing of the tools shown.
    assert!(grips_verified(true, None, true, false) && grips_verified(true, Some(true), true, false));
    assert!(!grips_verified(false, Some(true), true, false) && !grips_verified(true, Some(false), true, false) && !grips_verified(true, Some(true), false, false));
    assert!(grips_verified(true, Some(true), false, true), "lining up");
    // Verified, a grip that misses the camera keeps the tools pinned where they lay until it is proven
    // (`camera_reckon::grip_replay::a_grip_that_misses_the_camera_carries_nothing_before_it_is_proven`).
}

#[test]
fn the_parts_line_leaves_the_flight_recorder_its_session() {
    let line = 1_800u64;
    let hour = 3_600 / PARTS_LINE_EVERY.as_secs() + 60;
    assert!(hour * line < crate::overlay::vr_log::ROTATE_AT / 4, "{} KB an hour", hour * line / 1024);
    assert!(PARTS_LINE_EVERY_SANDBOX <= Duration::from_secs(1), "the sandbox's press script learns the parts from it (press.py learn)");
}

/// Batch 1206 round 2 (Enzo: "all the buttons actually move from their old placement to the new one individually, rather than
/// disappearing and re-appearing"): from over the camera to above the left hand and back, every button leaves from where it was seen (no
/// pop), each on its own clock, travels without a jump between two frames at 90 Hz, takes no press on the way, and is there (pressable,
/// on its spring with no jump) within 0.4 s; the hand's own button comes back out of Center.
#[test]
fn the_camera_s_buttons_fly_to_their_new_place_one_by_one() {
    use orbiters_core::settings::CameraToolsOn;
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let camera = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
    // Two hands: one beside the camera, whose tools lie inside the picture's outline as seen square to it; and Astra's, low and well to
    // the side, whose tools are clear of it, so that every flight between them is held to stay clear.
    for (grip_at, clear_ends) in [([-0.25, 1.0, -0.35], false), ([-0.45, 0.92, -0.35], true)] {
    let grip = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], grip_at);
    let hand = camera_hand_plane(&grip, &head, camera.unit).unwrap();
    let dt = 1.0 / 90.0;
    let eyes = [[-0.032, 1.6, 0.], [0.032, 1.6, 0.]];
    let lay = |on: CameraToolsOn| -> HashMap<Zone, Quad> {
        let hand = (on != CameraToolsOn::Camera).then_some(&hand);
        camera_places(false, on).into_iter().filter(|p| on_the_hand(p.zone)).map(|p| (p.zone, camera_part_quad(&p, &camera, hand, &head, Some(eyes)))).collect()
    };
    for (from, to) in [(CameraToolsOn::Camera, CameraToolsOn::LeftHand), (CameraToolsOn::LeftHand, CameraToolsOn::Camera)] {
        let (before, after) = (lay(from), lay(to));
        let seen: HashMap<Zone, Matrix34> = before.iter().map(|(z, q)| (*z, q.transform)).collect();
        let start = 5.0;
        let mut flights = flights_for(&seen, start);
        assert!(flights.contains_key(&Zone::CameraClose));
        for (zone, flight) in &flights {
            assert!(flight.start + FLIGHT_S <= start + FLIGHTS_WITHIN_S, "{zone:?} would land past the deadline");
        }
        let mut jelly = HashMap::new();
        let mut last: HashMap<Zone, V3> = HashMap::new();
        let mut arrived: HashMap<Zone, f32> = HashMap::new();
        let mut leaving = Vec::new();

        let mut crossed_checked = 0;
        let mut routed = 0;
        for frame in 0..=60 {
            let now = start + frame as f32 * dt;
            for (zone, target) in &after {
                let placed = camera_places(false, to).into_iter().find(|p| p.zone == *zone).unwrap();
                let flying = flights.contains_key(zone);
                // Over the camera's panel only when the tools go back to it: on a hand they lie rigid on it (batch 1213).
                let place = camera_placing(*zone, &placed, target, true, camera.unit, &mut jelly, &mut flights, now, dt, Aimed::default(), to == CameraToolsOn::Camera, Some((&camera, eyes)));
                let at = match place {
                    Placing::At(m) => space::position(&m),
                    Placing::Room => space::position(&target.transform),
                };
                // Astra's review: no part in flight is over VRChat's picture (its outline, and the gap over its top edge), measured
                // square to the picture. A flight whose own landing place lies there (a hand held beside the camera, here) cannot
                // promise it: where the hand lays the tools is not this flight's to change.
                let over = |p: V3| {
                    let rel = space::sub(p, space::position(&camera.frame));
                    let (x, y) = (space::dot(rel, space::axis(&camera.frame, 0)) / camera.unit, space::dot(rel, space::axis(&camera.frame, 1)) / camera.unit);
                    let (hw, hh) = (placed.rect.width() / 2.0, placed.rect.height() / 2.0);
                    (x.abs() < zones::CAMERA_HALF[0] + hw - 0.5 && y - hh < zones::CAMERA_HALF[1] + zones::CAMERA_CLUSTER_GAP - 0.5 && y + hh > -zones::CAMERA_HALF[1] + 0.5, x, y)
                };
                let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                if flying && !over(space::position(&target.transform)).0 && !over(space::position(was)).0 {
                    let (o, x, y) = over(at);
                    assert!(!o, "{from:?} to {to:?}: {zone:?} over the picture at {now} ({x:.1}, {y:.1})");
                    crossed_checked += 1;
                }
                if frame == 0 {
                    let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                    routed += usize::from(around_the_picture(space::position(was), space::position(&target.transform), &camera, &placed).is_some());
                    assert!(space::length(space::sub(at, space::position(was))) < 1e-4, "{zone:?} pops at the start");
                    leaving.push(*zone);
                }
                if let Some(prev) = last.get(zone) {
                    // A slide, never a jump: no frame takes more than a tenth of the way (its flight has 23 frames at 90 Hz).
                    let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                    // The way is the flight's own, round the picture where the straight one would cross it.
                    let (a, b) = (space::position(was), space::position(&target.transform));
                    let path = PicturePath::new(&camera, eyes, target);
                    let points = [vec![a], flight_corners(&Flight { from: *was, start }, &target.transform, &path, &placed), vec![b]].concat();
                    let way = points.windows(2).map(|w| space::length(space::sub(w[1], w[0]))).sum::<f32>().max(0.01);
                    assert!(space::length(space::sub(at, *prev)) < way * 0.1, "{zone:?} jumps {} m of {way} in a frame at {now}", space::length(space::sub(at, *prev)));
                }
                last.insert(*zone, at);
                if !flights.contains_key(zone) && !arrived.contains_key(zone) {
                    arrived.insert(*zone, now - start);
                    assert!(space::length(space::sub(at, space::position(&target.transform))) < 0.006, "{zone:?} arrives off its place");
                }
                let _ = flying;
            }
        }
        assert_eq!(arrived.len(), after.len(), "{from:?} to {to:?}: every part arrives");
        if to == CameraToolsOn::Camera && clear_ends {
            assert!(crossed_checked > 50, "back over the camera every flight is checked clear of the picture ({crossed_checked} frames)");
            assert!(routed > 0, "the straight way back from the hand would cross the picture: some flights go round it");
        }
        assert!(arrived.values().all(|t| *t <= FLIGHTS_WITHIN_S + dt), "{from:?} to {to:?}: arrivals {arrived:?}");
        let mut times: Vec<f32> = arrived.values().copied().collect();
        times.sort_by(f32::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        assert!(times.len() >= 5, "one by one, not all at once: {times:?}");
        // Mid-flight a button takes no press: `seen_at` is given `shown && !flying` (`vr.rs`'s turn), shown here directly.
        let mut flights = flights_for(&seen, 0.0);
        let probe = *after.keys().find(|z| z.in_camera_cluster()).unwrap();
        assert!(flights.get(&probe).unwrap().pose(&after[&probe].transform, 0.1).is_some(), "{probe:?} is still on its way at 0.1 s");
        assert_eq!(seen_at(after[&probe], &Placing::Room, !flights.contains_key(&probe)).width, 0.0);
        flights.clear();
    }
    }
}

/// Batch 1206: the cluster over the camera is the same on either side, stands up from the camera's edge with the clearance (VRChat's row of
/// buttons and the words under it go sideways as before), and above a hand brings its own Center and other hand, the count staying on
/// the camera.
#[test]
fn the_camera_s_places_over_the_camera_and_above_a_hand() {
    use orbiters_core::settings::CameraToolsOn;
    let left = camera_places(false, CameraToolsOn::Camera);
    let right = camera_places(true, CameraToolsOn::Camera);
    for (l, r) in left.iter().zip(&right) {
        assert_eq!(l.zone, r.zone);
        if l.zone.in_camera_cluster() || l.zone == Zone::CameraCount {
            assert_eq!(l.rect, r.rect, "{:?} is not mirrored", l.zone);
        }
    }
    let mut out = left.clone();
    camera_column_out(&mut out, 30.0, false, false);
    for (before, after) in left.iter().zip(&out) {
        let moved = after.rect.center() - before.rect.center();
        if before.zone.in_camera_cluster() || before.zone == Zone::CameraCount {
            assert!(moved.x == 0.0 && moved.y < 0.0, "{:?} stands up ({moved:?})", before.zone);
        } else if matches!(before.zone, Zone::CameraRecord | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare) {
            assert!(moved.y == 0.0 && moved.x < 0.0, "{:?} goes aside ({moved:?})", before.zone);
        } else {
            assert_eq!(moved, egui::Vec2::ZERO, "{:?}", before.zone);
        }
    }
    for (on, hand) in [(CameraToolsOn::LeftHand, 0usize), (CameraToolsOn::RightHand, 1)] {
        let places = camera_places(false, on);
        let zones: Vec<Zone> = places.iter().map(|p| p.zone).collect();
        let mut unique = zones.clone();
        unique.sort_by_key(|z| format!("{z:?}"));
        unique.dedup();
        assert_eq!(unique.len(), zones.len(), "no part twice: {zones:?}");
        let own = if hand == 0 { Zone::CameraLeftHand } else { Zone::CameraRightHand };
        assert!(!zones.contains(&own), "the hand it floats above has no button");
        assert!(zones.contains(&Zone::CameraReposition), "Center");
        assert_eq!(places.iter().filter(|p| p.zone == Zone::CameraCount).count(), 1);
        // Above the hand, nothing moves sideways with VRChat's row, and the count stays over the camera's edge.
        let mut moved = places.clone();
        camera_column_out(&mut moved, 30.0, false, true);
        for (a, b) in places.iter().zip(&moved) {
            if on_the_hand(a.zone) {
                assert_eq!(a.rect, b.rect, "{:?}", a.zone);
            }
        }
    }
    // The hand's plane: the cluster's foot over the controller, facing the eyes, upright, in the camera's units.
    let grip = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.2, 1.1, -0.4]);
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let unit = 0.0007;
    let plane = camera_hand_plane(&grip, &head, unit).unwrap();
    assert_eq!(plane.unit, unit);
    let foot = space::apply(&plane.frame, [0.0, -zones::CAMERA_CLUSTER_FOOT * unit, 0.0]);
    assert!(space::length(space::sub(foot, [0.2, 1.1 + CAMERA_OVER_HAND_M, -0.4])) < 1e-4, "{foot:?}");
    let toward_eyes = space::unit(space::sub(space::position(&head), foot)).unwrap();
    assert!(space::dot(space::axis(&plane.frame, 2), toward_eyes) > 0.99);
    assert!(space::axis(&plane.frame, 1)[1] > 0.7, "upright");
    let world = zones::camera_cluster_on_hand(0).into_iter().find(|p| p.zone == Zone::CameraWorld).unwrap();
    let quad = camera_part_quad(&world, &camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]), Some(&plane), &head, Some([-0.032,0.032].map(|x| space::apply(&head,[x,0.,0.]))));
    assert!(space::position(&quad.transform)[1] > 1.1 + CAMERA_OVER_HAND_M, "the cluster floats above the hand");
}

/// Batch 1206 (Enzo: "the quick menu overlay doesn't display when the camera overlay is on ... vrchat allows displaying both at the same
/// time"): the camera's tools show beside the Quick Menu, and none of them lies over it or our parts round it.
#[test]
fn the_camera_s_tools_show_beside_the_quick_menu_without_covering_it() {
    use orbiters_core::settings::CameraToolsOn;
    // The area kept clear holds VRChat's menu and every part of ours round it, either hand, wing or strip.
    let [x0, y0, x1, y1] = quick_menu_area();
    assert!(x0 <= -352.0 && x1 >= 352.0 && y0 <= -262.0 && y1 >= 262.0, "{:?}", quick_menu_area());
    assert!(x1 - x0 < 1600.0 && y1 - y0 < 1000.0, "not the whole room: {:?}", quick_menu_area());
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let menu = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.25, -0.45]), unit: Tune::default().qm_unit };
    let laid = |camera: &Plane| -> Vec<Zone> {
        camera_places(false, CameraToolsOn::Camera)
            .iter()
            .filter(|p| p.zone.in_camera_cluster())
            .filter(|p| !over_the_quick_menu(&camera_part_quad(p, camera, None, &head, None), &menu))
            .map(|p| p.zone)
            .collect()
    };
    let cluster = Zone::CAMERA.iter().filter(|z| z.in_camera_cluster()).count();
    // Held off to the side of the menu: all of it shows.
    assert_eq!(laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.75, 1.25, -0.45])).len(), cluster);
    // Held well in front of it (VRChat draws its camera there over the menu): all of it shows too.
    assert_eq!(laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, -0.25])).len(), cluster);
    // Held right over the menu, in its plane: what would cover it steps away.
    let over = laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.05, -0.46]));
    assert!(over.len() < cluster, "{over:?}");
    // The opening keeps the Quick Menu (the companion's state) - see the_camera_opening_closes_the_wheel_and_keeps_the_quick_menu.
}

/// Batch 1235, "Grab to drag": every tool over the camera goes with the drag as one, what lies on VRChat's picture stays on the picture; and a
/// drag made while the panel's place was only guessed takes the picture's frame along, since that is where the person saw it.
#[test]
fn dragged_tools_go_as_one_and_the_picture_s_frame_stays_on_the_picture() {
    use crate::overlay::orbit::camera_reckon::{then, undone};
    use orbiters_core::settings::CameraToolsOn;
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
    let camera = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
    let from = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.1, 1.2, -0.4]);
    let (s, c) = 0.2f32.sin_cos();
    let to = space::from_axes([c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0], [0.16, 1.27, -0.38]);
    for known in [true, false] {
        let mut drag = crate::overlay::orbit::tools_drag::ToolsDrag::default();
        if known {
            drag.confirmed();
        }
        drag.begin(CameraToolsOn::Camera, 1, false, &from, &camera.frame);
        drag.follow(CameraToolsOn::Camera, &camera.frame, [None, Some(to)]);
        drag.end();
        let on = |frame: Matrix34| Some(Plane { frame, unit: camera.unit });
        let (picture, tools) = (on(drag.picture(&camera.frame)), on(drag.placed(CameraToolsOn::Camera, &camera.frame)));
        let by_hand = then(&to, &undone(&from));
        for placed in camera_places(false, CameraToolsOn::Camera) {
            if placed.zone == Zone::CameraCaption {
                continue; // It turns to face who reads it.
            }
            let lies = |plane: Plane| camera_part_quad(&placed, &plane, None, &head, None).transform;
            let is = lies(camera_plane_for(placed.zone, on(camera.frame), picture, tools).unwrap());
            let still = lies(camera);
            let stays = matches!(placed.zone, Zone::CameraLineUp | Zone::CameraPattern) || (known && on_the_picture(placed.zone));
            // The page stands up from the camera's edge by its own tilt: only its foot is carried.
            if matches!(placed.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList) {
                continue;
            }
            let want = if stays { still } else { then(&by_hand, &still) };
            let off = space::length(space::sub(space::position(&is), space::position(&want)));
            assert!(off < 1e-3, "{:?} (known {known}): {:.1} mm from where the hand took it", placed.zone, off * 1000.0);
        }
        assert_eq!(drag.aside(CameraToolsOn::Camera), known);
    }
}

/// Batch 1206: SteamVR has 128 overlay slots for everyone (slots.rs). The Quick Menu's parts, a page and the camera's all up together stay
/// well under what N4N0 may take, and the camera's parts give their slots back as soon as they are not up.
#[test]
fn the_quick_menu_and_the_camera_together_fit_in_steamvr_s_slots() {
    use orbiters_core::settings::CameraToolsOn;
    let mut up: Vec<Zone> = quick_menu_places(1).into_iter().map(|p| p.zone).collect();
    up.extend([Zone::Takeover, Zone::SheetBack, Zone::SheetPeek, Zone::SheetCorner]);
    let camera: Vec<Zone> = camera_places(false, CameraToolsOn::Camera).into_iter().map(|p| p.zone).collect();
    let hand: Vec<Zone> = camera_places(false, CameraToolsOn::LeftHand).into_iter().map(|p| p.zone).collect();
    up.extend(camera.iter().chain(&hand).copied());
    up.sort_by_key(|z| format!("{z:?}"));
    up.dedup();
    // Never up with Stop, whose place it takes ([`panels::needed`]).
    up.retain(|zone| *zone != Zone::QmShare);
    // Every part a slot at most (the cluster takes one per button); a third of SteamVR's slots at most, so the 3D view, VRChat's and
    // other programs' overlays keep room.
    assert!(up.len() <= 48, "{} parts: {up:?}", up.len());
    assert!(camera.len() <= Zone::CAMERA.len() && hand.len() <= Zone::CAMERA.len());
    // Slots given back: every camera part with a slot that is not up, and nothing else.
    let mut handles: HashMap<Zone, vr::OverlayHandle> = HashMap::new();
    for (i, zone) in [Zone::CameraWorld, Zone::CameraPeople, Zone::CameraTimer, Zone::WingWorlds, Zone::QmCaption].into_iter().enumerate() {
        handles.insert(zone, i as u64 + 1);
    }
    let mut back = camera_parts_to_give_back(&handles, &[Zone::CameraWorld, Zone::WingWorlds]);
    back.sort_by_key(|z| format!("{z:?}"));
    assert_eq!(back, vec![Zone::CameraPeople, Zone::CameraTimer]);
}

/// Batch 1210, Settings' Left/Right hand ring: with both on (the default, and every settings file from before them) what shows is decided
/// exactly as before them, for every menu VRChat can show, either hand, the standalone menu, the camera, and both master switches.
#[test]
fn both_hand_rings_on_show_exactly_what_showed_before_the_switches() {
    use orbiters_core::settings::OrbitSettings;
    // The decision as it was before the switches (0.3.14-nightly.31), word for word.
    let before = |open: Open, standalone: bool, settings: &OrbitSettings, camera: bool| match open {
        _ if standalone => Some(Around::QuickMenu),
        Open::QuickMenu(_) if settings.around_quick_menu() => Some(Around::QuickMenu),
        Open::Wheel(_) if settings.around_wheel() => Some(Around::Wheel),
        Open::Closed if camera => Some(Around::Camera),
        _ => None,
    };
    let saved: orbiters_core::settings::Settings = serde_json::from_value(serde_json::json!({ "orbit": { "wheel": true, "quick_menu": true } })).unwrap();
    assert!(saved.orbit.wheel_left && saved.orbit.wheel_right, "a settings file from before has both rings on");
    let mut cases = 0;
    for (wheel, quick_menu) in [(true, true), (true, false), (false, true), (false, false)] {
        let settings = OrbitSettings { wheel, quick_menu, ..saved.orbit };
        for open in [Open::Closed, Open::QuickMenu(0), Open::QuickMenu(1), Open::Wheel(0), Open::Wheel(1)] {
            for (standalone, camera) in [(false, false), (false, true), (true, false), (true, true)] {
                assert_eq!(menu_to_show(open, standalone, &settings, camera), before(open, standalone, &settings, camera), "{open:?} {standalone} {camera} wheel {wheel} qm {quick_menu}");
                cases += 1;
            }
        }
        // The slots given back: the camera's alone, as before.
        let handles: HashMap<Zone, vr::OverlayHandle> = [Zone::WheelWorlds, Zone::WheelHide, Zone::CameraPeople, Zone::WingWorlds].into_iter().zip(1..).collect();
        let mut back = parts_to_give_back(&handles, &[], !settings.around_wheel_in_vr());
        back.sort_by_key(|z| format!("{z:?}"));
        let expected = if wheel { vec![Zone::CameraPeople] } else { vec![Zone::CameraPeople, Zone::WheelHide, Zone::WheelWorlds] };
        assert_eq!(back, expected);
    }
    assert_eq!(cases, 80);
}

/// A hand's ring off hides our ring on that hand and nothing else: VRChat's own menus on that hand are still followed press by press (its
/// Action Menu opens and closes, its Quick Menu taps), so the other hand's ring still keeps VRChat's rule of no wheel over an open menu, and our
/// Quick Menu parts still show on the hand whose ring is off.
#[test]
fn a_hand_ring_off_hides_only_our_ring_and_vrchat_s_menus_are_still_followed() {
    use orbiters_core::settings::OrbitSettings;
    let t0 = Instant::now();
    for quick_menu in [true, false] {
        let left_off = OrbitSettings { wheel_left: false, quick_menu, ..Default::default() };
        let shown = |open| menu_to_show(open, false, &left_off, false);
        let mut b = fresh(t0);
        // The left hold: VRChat's Action Menu, followed; our ring is not shown on that hand.
        assert_eq!(run(&mut b, t0, &[(0, 100, 900)], 1000), Open::Wheel(0));
        assert_eq!(shown(b.open()), None);
        // VRChat closes its Action Menu at the next tap of that hand, and the tap after is its Quick Menu, with our parts beside it.
        assert_eq!(run_span(&mut b, t0, &[(0, 1200, 1300)], 1100, 1500), Open::Closed);
        assert_eq!(run_span(&mut b, t0, &[(0, 1700, 1800)], 1600, 2000), Open::QuickMenu(0));
        assert_eq!(shown(b.open()), quick_menu.then_some(Around::QuickMenu));
        // A right hold over the left Quick Menu: VRChat opens no wheel, and neither do we (it was taken for a ring when the left presses were dropped).
        assert_eq!(run_span(&mut b, t0, &[(1, 2200, 3200)], 2100, 3100), Open::QuickMenu(0), "no ring over VRChat's open Quick Menu");
        assert_eq!(run_span(&mut b, t0, &[(1, 2200, 3200), (0, 3400, 3500)], 3111, 3700), Open::Closed);
        // The right hand's ring is untouched.
        assert_eq!(run_span(&mut b, t0, &[(1, 4000, 5000)], 3800, 5200), Open::Wheel(1));
        assert_eq!(shown(b.open()), Some(Around::Wheel));
        // Turned off while it shows: the next turn shows nothing of ours, and VRChat's wheel is still followed until it closes.
        let both_off = OrbitSettings { wheel_right: false, ..left_off };
        assert_eq!(menu_to_show(b.open(), false, &both_off, false), None);
        assert_eq!(run_span(&mut b, t0, &[(1, 5400, 5500)], 5300, 5700), Open::Closed);
    }
}

/// Batch 1228, the users' complaints about the menu button with default settings: what the wheel's look at the eye's picture says, against
/// what the button says. `looks` are (asked at, answer) in ms: a wheel there, none, unreadable.
fn looked(b: &mut MenuButtons, w: &mut super::super::qm_buttons::WheelCheck, hand: usize, t0: Instant, looks: &[(u64, Option<bool>)]) {
    for &(ms, found) in looks {
        w.ask(at(t0, ms));
        b.wheel_looked(w, hand, at(t0, ms + 30), at(t0, ms), found);
    }
}

/// What our parts show for what the buttons say, default settings, N4N0's own menu closed.
fn ours(open: Open) -> Option<Around> {
    menu_to_show(open, false, &orbiters_core::settings::OrbitSettings::default(), false)
}

/// "When I turned on the wheel, the cover layer of the wheel couldn't be opened properly. Then, when I turned off the wheel, n4n0 [...] started
/// again", and "holding down the button for the action wheel, then clicking the same button regularly to exit it will pull up the floating
/// orbiters menu despite the mini menu not being up at all". On a headset whose picture never shows this look VRChat's wheel, the ring waited for
/// it and never came, and two looks that found no wheel took VRChat's wheel as gone: the tap that left it was then a tap over nothing, our Quick
/// Menu's parts with no Quick Menu of VRChat's.
#[test]
fn hold_for_the_wheel_then_tap_to_leave_it_opens_nothing_of_ours() {
    use super::super::qm_buttons::WheelCheck;
    let t0 = Instant::now();
    // Evidence missing (unreadable), contradicting the hold (no wheel found), found once only (the sandbox, 2026-12-19: one look in some
    // thirty found the wheel, and the misses after it took VRChat's wheel, still up, as gone), and arriving late (looks too old to count).
    for evidence in ["unreadable", "none found", "found once"] {
        let found = |i: usize| match evidence { "unreadable" => None, "none found" => Some(false), _ => Some(i == 1) };
        for hand in [0, 1] {
            let (mut b, mut w) = (fresh(t0), WheelCheck::default());
            assert_eq!(run(&mut b, t0, &[(hand, 100, 900)], 100 + HOLD.as_millis() as u64 + 20), Open::Wheel(hand), "hold: VRChat's wheel");
            w.start(at(t0, 350));
            assert_eq!(ours(b.open()), Some(Around::Wheel), "our ring with it at once, with no look yet");
            looked(&mut b, &mut w, hand, t0, &[(400, found(0)), (520, found(1)), (700, found(2)), (850, found(3))]);
            assert_eq!(run_span(&mut b, t0, &[(hand, 100, 900)], 360, 1200), Open::Wheel(hand), "{evidence} on {hand}: still VRChat's wheel after the release");
            looked(&mut b, &mut w, hand, t0, &[(1000, found(4)), (1120, found(5))]);
            assert_eq!(ours(b.open()), Some(Around::Wheel));
            // The same button, a tap: VRChat closes its wheel and opens nothing.
            assert_eq!(run_span(&mut b, t0, &[(hand, 1500, 1610)], 1200, 2000), Open::Closed, "{evidence} on {hand}: leaving the wheel");
            assert_eq!(ours(b.open()), None, "{evidence} on {hand}: nothing of ours");
            // Hold, release, tap once more, then a tap opens the Quick Menu as VRChat does.
            assert_eq!(run_span(&mut b, t0, &[(hand, 2200, 2800)], 2000, 3000), Open::Wheel(hand));
            assert_eq!(run_span(&mut b, t0, &[(hand, 3200, 3300)], 3000, 3500), Open::Closed);
            assert_eq!(run_span(&mut b, t0, &[(hand, 3800, 3900)], 3500, 4100), Open::QuickMenu(hand));
            assert_eq!(ours(b.open()), Some(Around::QuickMenu));
        }
    }
    // A late answer (its look asked more than a moment before) never decides.
    let (mut b, mut w) = (fresh(t0), WheelCheck::default());
    run(&mut b, t0, &[(1, 100, 900)], 1000);
    w.start(at(t0, 350));
    for ms in [400, 520] {
        w.ask(at(t0, ms));
        assert!(!b.wheel_looked(&mut w, 1, at(t0, ms + 600), at(t0, ms), Some(true)));
    }
    assert_eq!(w.trusted(), 0, "too late to count");
}

/// The look keeps its use where it can see the wheel: a wheel VRChat took away by itself (its camera chosen on it, OSC off) takes our ring with it,
/// and the next tap is VRChat's Quick Menu, as VRChat does.
#[test]
fn a_look_that_has_seen_the_wheel_takes_our_ring_away_when_it_goes() {
    use super::super::qm_buttons::WheelCheck;
    let t0 = Instant::now();
    let (mut b, mut w) = (fresh(t0), WheelCheck::default());
    assert_eq!(run(&mut b, t0, &[(0, 100, 700)], 800), Open::Wheel(0));
    w.start(at(t0, 350));
    looked(&mut b, &mut w, 0, t0, &[(400, Some(true)), (520, Some(true)), (640, Some(false)), (760, Some(false))]);
    assert_eq!(b.open(), Open::Wheel(0), "two looks that found it are no proof yet");
    looked(&mut b, &mut w, 0, t0, &[(880, Some(true)), (1000, Some(true)), (1120, Some(true)), (1240, Some(false))]);
    assert_eq!(b.open(), Open::Wheel(0), "one look that finds none is not enough");
    looked(&mut b, &mut w, 0, t0, &[(1360, Some(false))]);
    assert_eq!(b.open(), Open::Closed, "two in a row, from a look that saw it steadily: gone");
    assert_eq!(run(&mut b, t0, &[(0, 1500, 1600)], 1800), Open::QuickMenu(0), "the next tap is VRChat's Quick Menu");
    // Proven at two openings, a look may say gone before it saw this opening's wheel (a hand turned away at once).
    let (mut b, mut w) = (fresh(t0), WheelCheck::default());
    for (n, from) in [0u64, 2000].into_iter().enumerate() {
        run_span(&mut b, t0, &[(1, from + 100, from + 700)], from, from + 800);
        w.start(at(t0, from + 350));
        looked(&mut b, &mut w, 1, t0, &[(from + 400, Some(true)), (from + 520, Some(true)), (from + 640, Some(true))]);
        assert_eq!(w.trusted(), n as u8 + 1);
        run_span(&mut b, t0, &[(1, from + 1000, from + 1100)], from + 800, from + 1300);
        assert_eq!(b.open(), Open::Closed);
    }
    run_span(&mut b, t0, &[(1, 4100, 4700)], 4000, 4800);
    w.start(at(t0, 4350));
    looked(&mut b, &mut w, 1, t0, &[(4700, Some(false)), (4820, Some(false))]);
    assert_eq!(b.open(), Open::Closed);
}

/// The sequences the brief names, at human pace, both hands, default settings (VRChat's double tap off unless its setting says on).
#[test]
fn menu_button_sequences_end_in_vrchats_state() {
    let t0 = Instant::now();
    let hold = HOLD.as_millis() as u64;
    for hand in [0, 1] {
        let other = 1 - hand;
        // A tap just under the hold, and just over it.
        assert_eq!(run(&mut fresh(t0), t0, &[(hand, 100, 100 + hold - 20)], 600), Open::QuickMenu(hand), "tap within the hold's window");
        assert_eq!(run(&mut fresh(t0), t0, &[(hand, 100, 100 + hold + 30)], 600), Open::Wheel(hand), "just past it");
        // Fast tap-tap with VRChat's double tap off: its Quick Menu, then closed.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(hand, 100, 180), (hand, 260, 340)], 500), Open::Closed);
        // With it on: its Main Menu, and nothing of ours.
        let mut b = fresh(t0);
        b.set_rule(HOLD, true, true);
        assert_eq!(run(&mut b, t0, &[(hand, 100, 180), (hand, 260, 340)], 500), Open::Closed);
        assert!(b.main_menu());
        // The wheel held open, the other hand's tap: VRChat's Quick Menu on that hand; its tap closes it.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(hand, 100, 800)], 900), Open::Wheel(hand));
        assert_eq!(run(&mut b, t0, &[(other, 1000, 1100)], 1200), Open::QuickMenu(other));
        assert_eq!(run(&mut b, t0, &[(other, 1300, 1400)], 1500), Open::Closed);
        // A tap during the other hand's hold: the Quick Menu on the tapping hand, the held press opens nothing after.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(hand, 100, 1000), (other, 500, 600)], 1200), Open::QuickMenu(other));
    }
}

/// The sandbox's inlet through the panels' own turn, against the stand-in of SteamVR: the computer screen's words reach it with every menu down and
/// with one up (12-25: with them down the panels took them, and nothing in a headset turn opened the screen), and the panels' words stay theirs.
#[cfg(windows)]
#[test]
fn the_screens_words_reach_it_with_the_menus_down_and_up() {
    use crate::overlay::floating::screen::stand_in;
    use orbiters_core::locks::Locked;
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, "cc.orbiters.test.inlet", backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running, snap.vrchat.world.in_world) = (true, true, true, true);
    let snap = Arc::new(snap);
    let mut turn = |orbit: &mut OrbitVr| {
        let cx = Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap: &snap,
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere: false,
            in_game: true,
            before: None,
            mirror: None,
            frame: 1.0 / 90.0,
            game_frame: None,
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        };
        orbit.update(cx);
    };
    let mut say = |orbit: &mut OrbitVr, word: &str| {
        stand_in::take_asked();
        SAID.with_borrow_mut(|said| said.push_back(word.into()));
        for _ in 0..50 {
            turn(orbit);
            if SAID.with_borrow(|said| said.is_empty()) {
                return stand_in::take_asked();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{word}: nothing read the inlet");
    };
    say(&mut orbit, "CloseSheet");
    assert!(!orbit.last_shown, "the menus are down");
    assert_eq!(say(&mut orbit, "screen right button trigger"), Some((1, true)), "menus down");
    assert_eq!(say(&mut orbit, "CloseSheet"), None, "the panels' own");
    orbit.ask_standalone(super::super::standalone::Ask::Open);
    let until = Instant::now() + Duration::from_secs(20);
    while !orbit.last_shown {
        assert!(Instant::now() < until, "the menu never came up");
        say(&mut orbit, "screen off");
    }
    assert_eq!(say(&mut orbit, "screen left button"), Some((0, false)), "a menu up");
    assert!(orbit.last_shown, "it was still up");
}

/// A part whose first picture comes while its menu is on a controller, or whose overlay is made anew then, is told on that controller from the first: never in
/// the room for a turn, beside a menu that goes with the hand.
#[test]
fn a_part_that_comes_while_its_menu_is_held_is_on_the_controller_from_the_first() {
    use super::{tell_part, Sent, Tell, Wanted, Zone};
    use std::cell::RefCell;
    #[derive(Default)]
    struct Recorder(RefCell<Vec<(u64, Option<u32>)>>);
    impl Tell for Recorder {
        fn show(&self, _: u64) -> Result<(), i32> {
            Ok(())
        }
        fn hide(&self, _: u64) -> Result<(), i32> {
            Ok(())
        }
        fn width(&self, _: u64, _: f32) -> Result<(), i32> {
            Ok(())
        }
        fn alpha(&self, _: u64, _: f32) -> Result<(), i32> {
            Ok(())
        }
        fn transform(&self, h: u64, _: &super::Matrix34) -> Result<(), i32> {
            self.0.borrow_mut().push((h, None));
            Ok(())
        }
        fn transform_on(&self, h: u64, device: u32, _: &super::Matrix34) -> Result<(), i32> {
            self.0.borrow_mut().push((h, Some(device)));
            Ok(())
        }
    }
    let (tell, mut sent) = (Recorder::default(), Sent::default());
    let wanted = Wanted::Shown { width: 0.1, transform: super::Matrix34::IDENTITY, alpha: 1.0 };
    let both = [Zone::WingWorlds, Zone::WingYouTube];
    let held = |_| Some((2, super::Matrix34::IDENTITY));
    let told = |sent: &mut Sent, zone, handle| {
        tell_part(&tell, sent, zone, handle, wanted);
        std::mem::take(&mut *tell.0.borrow_mut())
    };
    sent.carry(&both, |_| None);
    assert_eq!(told(&mut sent, Zone::WingWorlds, 1), [(1, None)], "in the room");
    sent.carry(&both, held);
    assert_eq!(told(&mut sent, Zone::WingWorlds, 1), [(1, Some(2))], "taken by the hand");
    assert_eq!(told(&mut sent, Zone::WingYouTube, 2), [(2, Some(2))], "its first picture comes now");
    sent.forget(2);
    assert_eq!(told(&mut sent, Zone::WingYouTube, 3), [(3, Some(2))], "its overlay made anew");
    sent.carry(&both, |_| None);
    assert_eq!(told(&mut sent, Zone::WingYouTube, 3), [(3, None)], "let go");
    sent.forget(3);
    assert_eq!(told(&mut sent, Zone::WingYouTube, 4), [(4, None)], "and nothing is left of the hand");
}

/// Held by a grip, every part of the standalone menu is told on that controller, so SteamVR moves it with the hand at the headset's own rate; let go it is
/// told in the room again, at the same place.
#[cfg(windows)]
#[test]
fn the_held_menu_is_told_on_its_controller_and_let_go_stays_where_it_was() {
    use crate::overlay::floating::{screen::stand_in, space};
    use orbiters_core::locks::Locked;
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, "cc.orbiters.test.held", backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running, snap.vrchat.world.in_world) = (true, true, true, true);
    snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::Dust;
    let plain = Arc::new(snap.clone());
    snap.settings.orbit.vr_pages_on_controller = true;
    let snap = Arc::new(snap);
    let (game, smoother) = (std::cell::Cell::new(None), std::cell::Cell::new(true));
    let mut with = |orbit: &mut OrbitVr, what: &dyn Fn(&mut OrbitVr, Cx)| {
        what(orbit, Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap: if smoother.get() { &snap } else { &plain },
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere: false,
            in_game: true,
            before: None,
            mirror: None,
            frame: 1.0 / 90.0,
            game_frame: game.get(),
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        });
    };
    let mut turn = |orbit: &mut OrbitVr| with(orbit, &|orbit, cx| drop(orbit.update(cx)));
    let controls = vr::stand_in::controls();
    let was = *controls.poses.locked();
    let parts = || -> Vec<(String, Option<u32>, Matrix34)> {
        controls.overlays().into_iter().filter(|(key, shown, _)| *shown && key.starts_with("cc.orbiters.test.held")).filter_map(|(key, _, at)| at.map(|(on, at)| (key, on, at))).collect()
    };
    let in_the_room = |(key, on, at): (String, Option<u32>, Matrix34)| (key, on.map_or(at, |d| space::compose(&controls.poses.locked()[d as usize], &at)));
    orbit.ask_standalone(super::super::standalone::Ask::Open);
    let until = Instant::now() + Duration::from_secs(20);
    while !orbit.last_shown || parts().is_empty() {
        assert!(Instant::now() < until, "the menu never came up");
        turn(&mut orbit);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(parts().iter().all(|(_, on, _)| on.is_none()), "in the room: {:?}", parts());
    orbit.standalone.grip([false, true], [false, true], [Some(was[1]), Some(was[2])], &was[0]);
    assert_eq!(orbit.standalone.held(), Some(1));
    orbit.grip_was = [false, true];
    // Taken while its parts still come up, one after the other: at every turn all that shows is on the controller, a part just come too. Then at rest, so
    // that what moves from here on is the hand's doing and no tile on its way to its place.
    let at_rest = |orbit: &OrbitVr| orbit.panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled());
    let until = Instant::now() + Duration::from_secs(20);
    let mut turns = 0;
    while turns < 12 || !at_rest(&orbit) {
        assert!(Instant::now() < until, "the menu never came to rest");
        if turns < 12 {
            controls.poses.locked()[2].m[0][3] += 0.01 * turns as f32 / 12.0;
        }
        turn(&mut orbit);
        let held = parts();
        assert!(!held.is_empty() && held.iter().all(|(_, on, _)| *on == Some(2)), "on the right controller, turn {turns}: {held:?}");
        turns += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    turn(&mut orbit);
    let held = parts();
    // Closed in the hand, what is left of it stays on that controller, in its place in the hand, while the hand goes on.
    let gone: Vec<Zone> = orbit.panels.all().map(|p| p.zone).collect();
    let mut leaves = (orbit.riding.of(&gone), gone);
    assert!(leaves.0.device() == Some(2) && leaves.0.held().is_some());
    (orbit.going, orbit.leaving) = leaves;
    let now = *controls.poses.locked();
    controls.poses.locked()[2].m[1][3] += 0.05;
    with(&mut orbit, &|orbit, mut cx| orbit.ride_on(&mut cx));
    assert!(orbit.going_on.is_some_and(|(device, _)| device == 2));
    for (key, on, at) in parts() {
        let was = held.iter().find(|(k, ..)| *k == key).unwrap();
        assert!(on == Some(2) && space::near(&at, &was.2, 0.03, 0.01), "{key}: {on:?} {at:?}, in the hand it was {:?}", was.2);
    }
    *controls.poses.locked() = now;
    with(&mut orbit, &|orbit, mut cx| orbit.ride_on(&mut cx));
    orbit.going.clear();
    orbit.leaving.clear();
    let mut turn = |orbit: &mut OrbitVr| with(orbit, &|orbit, cx| drop(orbit.update(cx)));
    let held: Vec<_> = held.into_iter().map(in_the_room).collect();
    orbit.grip_was = [false; 2];
    turn(&mut orbit);
    turn(&mut orbit);
    let left = parts();
    *controls.poses.locked() = was;
    assert!(left.iter().all(|(_, on, _)| on.is_none()), "in the room again: {left:?}");
    for (key, _, at) in left {
        if let Some((_, before)) = held.iter().find(|(k, _)| *k == key) {
            let off = (0..3).map(|i| (at.m[i][3] - before.m[i][3]).powi(2)).sum::<f32>().sqrt();
            assert!(off < 0.001, "{key} jumped {off} m");
        }
    }
    // VRChat's Quick Menu, with a page of ours over it: on the hand's controller while VRChat is slower than the headset, in the room while it keeps up and
    // with the tiles alone, which lie beside VRChat's own menu.
    orbit.ask_standalone(super::super::standalone::Ask::Toggle);
    turn(&mut orbit);
    orbit.buttons.open = Open::QuickMenu(1);
    turn(&mut orbit);
    orbit.panels.open_sheet(super::super::panels::Sheet::VideoHistory, "Video history", &snap);
    let until = Instant::now() + Duration::from_secs(20);
    while !orbit.last_shown || parts().is_empty() {
        assert!(Instant::now() < until, "the page never came up: {:?}", orbit.buttons.open);
        turn(&mut orbit);
        std::thread::sleep(Duration::from_millis(5));
    }
    let until = Instant::now() + Duration::from_secs(20);
    while !at_rest(&orbit) {
        assert!(Instant::now() < until, "the page never came to rest");
        turn(&mut orbit);
        std::thread::sleep(Duration::from_millis(5));
    }
    turn(&mut orbit);
    let all_on = |device: Option<u32>| {
        let up = parts();
        assert!(!up.is_empty() && up.iter().all(|(_, on, _)| *on == device), "{device:?}: {up:?}");
        up.into_iter().map(in_the_room).collect::<Vec<_>>()
    };
    let room = all_on(None);
    game.set(Some(1.0 / 36.0));
    turn(&mut orbit);
    for (key, at) in all_on(Some(2)) {
        if let Some((_, before)) = room.iter().find(|(k, _)| *k == key) {
            assert!(space::near(&at, before, 0.02, 0.01), "{key} jumped: {before:?} {at:?}");
        }
    }
    // The page and the tiles beside it, all together, at once with its setting, both ways.
    assert!(parts().len() > 2 && parts().iter().any(|(key, ..)| key.contains("Wing")), "{:?}", parts());
    smoother.set(false);
    turn(&mut orbit);
    all_on(None);
    smoother.set(true);
    turn(&mut orbit);
    all_on(Some(2));
    // VRChat keeps up again: once it has for a while, and not at its first quick frames.
    game.set(Some(1.0 / 89.0));
    turn(&mut orbit);
    all_on(Some(2));
    // It asked for the room 2.6 seconds ago.
    *orbit.menu_way.other_since.as_mut().expect("the other way is asked for") -= Duration::from_millis(2600);
    turn(&mut orbit);
    turn(&mut orbit);
    all_on(None);
    game.set(Some(1.0 / 36.0));
    orbit.panels.close_sheet();
    for _ in 0..5 {
        turn(&mut orbit);
    }
    assert!(orbit.panels.takeover.is_none());
    all_on(None);
    *controls.poses.locked() = was;
}

/// Fast walk carries the person through the standing space (2027-01-01, the owner: "it teleports"): every part of the menu that stands before them is in
/// its place before them in every frame of the game, which is drawn from where the play space was as the frame began; by the driver's way it is told on
/// the headset for as long as that walk goes on. After it, it is told in the room again, in the same place before them.
#[cfg(windows)]
#[test]
fn the_menu_goes_with_the_person_while_fast_walk_carries_them() {
    use crate::overlay::floating::{screen::stand_in, space};
    use crate::overlay::room::Room;
    use orbiters_core::locks::Locked;
    use orbiters_smooth::WalkNow;
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, "cc.orbiters.test.walked", backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running, snap.vrchat.world.in_world) = (true, true, true, true);
    let snap = Arc::new(snap);
    let mut room = Room::default();
    let mut turn = |orbit: &mut OrbitVr, walk: WalkNow, soon: bool| {
        room.turn(&steamvr, walk, soon);
        orbit.room_is(room);
        drop(orbit.update(Cx {
            overlay: &overlay, steamvr: &steamvr, presenter: &mut presenter, snap: &snap, backend: &backend, actions: &mut actions,
            input_read: false, pads: &mut None, dashboard: false, elsewhere: false, in_game: true, before: None, mirror: None,
            frame: 1.0 / 72.0, game_frame: Some(1.0 / 24.0), world_status: Default::default(), prediction: 0.0, vsync: None,
        }));
    };
    let controls = vr::stand_in::controls();
    let was = *controls.poses.locked();
    // Each part before the headset at `head`: what the person sees of it.
    let seen = |head: Matrix34| -> Vec<(String, Option<u32>, Matrix34)> {
        controls.overlays().into_iter().filter(|(key, shown, _)| *shown && key.starts_with("cc.orbiters.test.walked")).filter_map(|(key, _, at)| at.map(|(on, at)| (key, on, if on == Some(0) { at } else { space::compose(&space::inverse(&head), &at) }))).collect()
    };
    let same = |what: &str, before: &[(String, Option<u32>, Matrix34)], on: Option<u32>, head: Matrix34| {
        let now = seen(head);
        assert_eq!(now.len(), before.len(), "{what}");
        for (key, device, at) in now {
            let (_, _, then) = before.iter().find(|(k, ..)| *k == key).unwrap();
            assert!(device == on && space::near(&at, then, 0.001, 1e-5), "{what}: {key} on {device:?} went from {then:?} to {at:?}");
        }
    };
    orbit.ask_standalone(super::super::standalone::Ask::Open);
    let until = Instant::now() + Duration::from_secs(20);
    while !orbit.last_shown || seen(was[0]).is_empty() || !orbit.panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled()) {
        assert!(Instant::now() < until, "the menu never came up");
        turn(&mut orbit, WalkNow::default(), false);
        std::thread::sleep(Duration::from_millis(5));
    }
    turn(&mut orbit, WalkNow::default(), false);
    let before = seen(was[0]);
    assert!(before.len() > 2, "{before:?}");
    same("at rest", &before, None, was[0]);
    let walk = |by: [f32; 3], play: bool| {
        controls.poses.locked().iter_mut().for_each(|m| (0..3).for_each(|i| m.m[i][3] += by[i]));
        if play {
            (0..3).for_each(|i| controls.carried.locked()[i] += by[i]);
        }
    };
    // Through the play space at 12 m/s: it moves at each turn of ours, and the game's frames are two to four turns long. A frame is put together with what is
    // told as the next begins, and was drawn from where the headset was as it began itself.
    let step = [0.1, 0.0, -0.13];
    let mut drawn = controls.poses.locked()[0];
    *controls.draws_from.locked() = Some(drawn);
    for n in 0..60 {
        if [0, 2, 6].contains(&(n % 9)) {
            same(&format!("the play space, turn {n}"), &before, None, drawn);
            drawn = controls.poses.locked()[0];
            *controls.draws_from.locked() = Some(drawn);
        }
        walk(step, true);
        turn(&mut orbit, WalkNow::default(), false);
    }
    let here = || controls.poses.locked()[0];
    *controls.draws_from.locked() = Some(here());
    turn(&mut orbit, WalkNow::default(), false);
    same("as the walk stops", &before, None, here());
    std::thread::sleep(Duration::from_millis(400));
    turn(&mut orbit, WalkNow::default(), false);
    same("still again after the play space", &before, None, here());
    // Through the driver: its walk is in the raw poses too.
    let mut by = [0.0f32; 3];
    for n in 0..48 {
        (0..3).for_each(|i| by[i] += step[i]);
        walk(step, false);
        turn(&mut orbit, WalkNow { offset: by, velocity: step.map(|v| v * 72.0) }, false);
        same(&format!("the driver, turn {n}"), &before, Some(0), here());
        // A turn of ours that comes late moves nothing either.
        walk([0.0; 3], false);
    }
    turn(&mut orbit, WalkNow { offset: by, velocity: [0.0; 3] }, false);
    same("just stopped", &before, Some(0), here());
    std::thread::sleep(Duration::from_millis(400));
    turn(&mut orbit, WalkNow { offset: by, velocity: [0.0; 3] }, false);
    same("stood still again", &before, None, here());
    *controls.poses.locked() = was;
    *controls.carried.locked() = [0.0; 3];
    *controls.draws_from.locked() = None;
}

/// The page closed with an effect while the tiles stay, on a hand that moves and with VRChat slow: the effect goes on the controller, the tiles lie in the
/// room, each as far behind the hand as without the other (batch 1237: they shared one memory of the way they went, and pushed each other ahead of the
/// hand and behind it at every turn, by centimetres). Seen only with a controller that says how fast it goes.
#[cfg(windows)]
#[test]
fn a_page_closing_with_an_effect_and_the_tiles_left_open_do_not_move_each_other() {
    use crate::overlay::floating::screen::stand_in;
    use orbiters_core::locks::Locked;
    const SPEED: f32 = 0.5;
    // The page, whichever way it is drawn.
    const SHEET: [Zone; 2] = [Zone::SheetBack, Zone::Takeover];
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, "cc.orbiters.test.beside", backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running, snap.vrchat.world.in_world) = (true, true, true, true);
    snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::Dust;
    snap.settings.orbit.vr_motion = orbiters_core::settings::VrMotion::Matched;
    let snap = Arc::new(snap);
    let mut with = |orbit: &mut OrbitVr, what: &dyn Fn(&mut OrbitVr, Cx)| {
        what(orbit, Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap: &snap,
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere: false,
            in_game: true,
            before: None,
            mirror: None,
            frame: 1.0 / 90.0,
            game_frame: Some(1.0 / 36.0),
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        });
    };
    let controls = vr::stand_in::controls();
    let was = *controls.poses.locked();
    // Where the tiles beside the menu are, in the room.
    let tile = || {
        controls.overlays().into_iter().find(|(key, up, _)| *up && key.starts_with("cc.orbiters.test.beside") && key.contains("Wing")).and_then(|(_, _, at)| at).map(|(on, at)| {
            assert_eq!(on, None, "the tiles lie in the room");
            at.m[0][3]
        })
    };
    with(&mut orbit, &|orbit, cx| drop(orbit.update(cx)));
    orbit.buttons.open = Open::QuickMenu(1);
    with(&mut orbit, &|orbit, cx| drop(orbit.update(cx)));
    orbit.panels.open_sheet(super::super::panels::Sheet::VideoHistory, "Video history", &snap);
    let until = Instant::now() + Duration::from_secs(20);
    while tile().is_none() || !SHEET.iter().any(|z| orbit.riding.rides(*z)) {
        assert!(Instant::now() < until, "the page never came up: {:?}, {:?}, {:?}", orbit.buttons.open, tile(), orbit.panels.all().map(|p| p.zone).collect::<Vec<_>>());
        with(&mut orbit, &|orbit, cx| drop(orbit.update(cx)));
        std::thread::sleep(Duration::from_millis(5));
    }
    // The hand goes to the right and says so.
    controls.speeds.locked()[2] = [SPEED, 0.0, 0.0];
    let start = Instant::now();
    let constant = snap.settings.orbit.vr_smoothing_quick_menu_ms / 1000.0;
    // For `ms`: the open menu's turns (`menu`) and those of what closes. How far the tiles, and the closing page, are at the end from where the smoothing
    // alone has them, stepped here at the same moments: how far that is behind the hand hangs on how long the turns take, so on how busy the computer is.
    let mut go = |orbit: &mut OrbitVr, ms: u64, menu: bool, mut going: Option<Riding>| -> (f32, f32) {
        let (since, mut last) = (Instant::now(), Vec::new());
        let (mut smooth, mut stepped) = (None, since);
        while since.elapsed() < Duration::from_millis(ms) {
            let now = Instant::now();
            let x = was[2].m[0][3] + SPEED * now.duration_since(start).as_secs_f32();
            controls.poses.locked()[2].m[0][3] = x;
            let hand = controls.poses.locked()[2];
            let x = smooth.get_or_insert(Smooth::at(&hand)).step(&hand, constant, now.duration_since(std::mem::replace(&mut stepped, now)).as_secs_f32()).m[0][3];
            let mut closing = f32::NAN;
            if let Some(ride) = going.take() {
                orbit.going = ride;
                with(orbit, &|orbit, mut cx| orbit.ride_on(&mut cx));
                assert!(orbit.going_on.is_some_and(|(device, _)| device == 2), "what closes goes on the controller");
                closing = SHEET.iter().find_map(|z| orbit.going.at(*z)).unwrap().m[0][3] - x;
                going = Some(std::mem::take(&mut orbit.going));
            }
            if menu {
                with(orbit, &|orbit, cx| drop(orbit.update(cx)));
            }
            last.push((tile().unwrap() - x, closing));
            std::thread::sleep(Duration::from_millis(5));
        }
        let end = &last[last.len() * 2 / 3..];
        (end.iter().map(|l| l.0).sum::<f32>() / end.len() as f32, end.iter().map(|l| l.1).sum::<f32>() / end.len() as f32)
    };
    go(&mut orbit, 400, true, None);
    let page = orbit.riding.of(&SHEET);
    orbit.panels.close_sheet();
    let (tiles_alone, _) = go(&mut orbit, 400, true, None);
    // What closes, by itself; then both.
    let (_, page_alone) = go(&mut orbit, 400, false, Some(page.clone()));
    go(&mut orbit, 300, true, None);
    let (tiles, page) = go(&mut orbit, 500, true, Some(page));
    controls.speeds.locked()[2] = [0.0; 3];
    *controls.poses.locked() = was;
    assert!((tiles - tiles_alone).abs() < 0.008, "the tiles: {tiles} m from where the smoothing has them, {tiles_alone} with nothing closing");
    assert!((page - page_alone).abs() < 0.008, "what closes: {page} m from where the smoothing has it, {page_alone} by itself");
}

/// Batch 1264: before VRChat has an instance our own menus open by its rule for these controllers, on the hand that pressed.
#[test]
fn our_own_menus_open_by_vrchats_rule() {
    let t0 = Instant::now();
    // Each switch as the controllers' own setting has it: a hold opens the wheel, or it does not.
    for (holds, held) in [(true, Around::Wheel), (false, Around::QuickMenu)] {
        for hand in 0..2 {
            let mut b = fresh(t0);
            b.set_rule(HOLD, holds, false);
            assert_eq!(own_menu(b.open()), None);
            assert_eq!(own_menu(run(&mut b, t0, &[(hand, 100, 200)], 300)), Some(Around::QuickMenu), "a tap");
            assert_eq!(own_menu(run(&mut b, t0, &[(hand, 400, 500)], 600)), None, "and closed by another");
            let open = run(&mut b, t0, &[(hand, 1000, 1700)], 1800);
            assert_eq!(own_menu(open), Some(held), "held, on hand {hand}, a hold opens the wheel: {holds}");
            assert!(matches!(open, Open::Wheel(h) | Open::QuickMenu(h) if h == hand));
        }
    }
}

/// The avatar worn and no instance joined: our wheel stands where the menu button calls it, and our Quick Menu with All tools in it at once. The person
/// arrives in an instance, and neither they nor any button of theirs is left with us. (VRChat's loading room, its scene in front, is no instance.)
#[cfg(windows)]
#[test]
fn our_own_menus_come_up_and_all_goes_at_the_arrival() {
    use super::super::before::{Ask, Pick, Worn};
    use crate::overlay::floating::screen::stand_in;
    use orbiters_core::locks::Locked;
    const KEY: &str = "cc.orbiters.test.before";
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, KEY, backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running) = (true, true, false);
    snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::None;
    let alone = Arc::new(snap.clone());
    snap.vrchat.running = true;
    let loading = Arc::new(snap.clone());
    snap.vrchat.world.in_world = true;
    let arrived = Arc::new(snap);
    let worn = Worn { avatar: true, mirror: false, trackers: true, calibrating: false };
    let mut turn = |orbit: &mut OrbitVr, snap: &Arc<Snapshot>, before: Option<Worn>, in_game: bool| {
        orbit.update(Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap,
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere: false,
            in_game,
            before,
            frame: 1.0 / 90.0,
            mirror: None,
            game_frame: None,
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        })
    };
    let controls = vr::stand_in::controls();
    let up = || -> Vec<String> { controls.overlays().into_iter().filter(|(key, shown, _)| *shown && key.starts_with(KEY)).map(|(key, ..)| key).collect() };
    turn(&mut orbit, &alone, Some(worn), false);
    // The Quick Menu again and again, no wheel between, whatever page it was left on: each time it comes with Home and stays.
    for (time, (snap, in_game)) in [(&alone, false), (&alone, false), (&loading, true), (&loading, true), (&alone, false)].into_iter().enumerate() {
        orbit.buttons.open = Open::QuickMenu(time % 2);
        let until = Instant::now() + Duration::from_secs(20);
        while !up().iter().any(|k| k.contains("QmBefore")) || !up().iter().any(|k| k.contains("SheetBack")) {
            assert_eq!(orbit.buttons.open(), Open::QuickMenu(time % 2), "opening {time}: it closed itself");
            assert!(Instant::now() < until, "opening {time}: never up: {:?}", up());
            turn(&mut orbit, snap, Some(worn), in_game);
            std::thread::sleep(Duration::from_millis(5));
        }
        (0..20).for_each(|_| drop(turn(&mut orbit, snap, Some(worn), in_game)));
        assert!(orbit.buttons.open() == Open::QuickMenu(time % 2) && orbit.panels.facts.sheet == Some(super::super::panels::Sheet::Launcher), "opening {time}");
        orbit.panels.open_sheet(super::super::panels::Sheet::Pictures, "Media", snap);
        turn(&mut orbit, snap, Some(worn), in_game);
        orbit.buttons.open = Open::Closed;
        let until = Instant::now() + Duration::from_secs(3);
        while !up().is_empty() {
            assert!(Instant::now() < until, "opening {time}: left once closed: {:?}", up());
            turn(&mut orbit, snap, Some(worn), in_game);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    for (open, snap, in_game, part) in [(Open::Wheel(1), &alone, false, Zone::WheelMenu), (Open::QuickMenu(0), &alone, false, Zone::QmBefore), (Open::Wheel(0), &loading, true, Zone::WheelMenu), (Open::QuickMenu(1), &loading, true, Zone::QmBefore)] {
        orbit.buttons.open = open;
        let until = Instant::now() + Duration::from_secs(20);
        while !up().iter().any(|k| k.contains(&format!("{part:?}"))) {
            assert!(Instant::now() < until, "{open:?}: {part:?} never came up: {:?}", up());
            turn(&mut orbit, snap, Some(worn), in_game);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(orbit.panels.sheet_open(), matches!(open, Open::QuickMenu(_)), "Home is there with the Quick Menu");
        // The mirror is asked for once, and the menu it was asked from stays.
        orbit.panels.before_picked.push(Pick::Mirror);
        let asked = turn(&mut orbit, snap, Some(worn), in_game);
        assert_eq!(asked.asks, [Ask::Mirror(true)]);
        assert!(!asked.clicked, "it clicked as it was pressed, a turn ago");
        assert_eq!(turn(&mut orbit, snap, Some(Worn { mirror: true, ..worn }), in_game).asks, []);
        assert!(orbit.buttons.open() == open && up().iter().any(|k| k.contains(&format!("{part:?}"))), "{open:?} went with the mirror");
        // The trackers are lined up as they arrive: the buttons are the person's again.
        orbit.panels.before_picked.push(Pick::Calibrate);
        assert_eq!(turn(&mut orbit, snap, Some(worn), in_game).asks, [Ask::Calibrate, Ask::Mirror(true)]);
        assert!(orbit.takes_triggers() && orbit.buttons.open() == Open::Closed, "nothing stands before the avatar");
        // And nothing of the menus stays before it while the trackers are lined up, a foot is not under the wheel.
        let lining = Worn { calibrating: true, mirror: true, ..worn };
        let until = Instant::now() + Duration::from_secs(3);
        while !up().is_empty() {
            assert!(Instant::now() < until, "{open:?}: left while lining up: {:?}", up());
            assert_eq!(turn(&mut orbit, snap, Some(lining), in_game).asks, []);
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..40 {
            assert_eq!(turn(&mut orbit, snap, Some(lining), in_game).asks, []);
            assert!(up().is_empty() && !orbit.panels.sheet_open(), "{open:?}: back while lining up: {:?}", up());
        }
        assert_eq!(turn(&mut orbit, &arrived, None, true).asks, [Ask::Leave, Ask::Mirror(false)]);
        assert!(!orbit.takes_triggers() && orbit.block.blocked() == [false; 2]);
        let until = Instant::now() + Duration::from_secs(3);
        while !up().is_empty() {
            assert!(Instant::now() < until, "{open:?}: left at the arrival: {:?}", up());
            turn(&mut orbit, &arrived, None, true);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!orbit.panels.sheet_open());
        // And the same button there is VRChat's: nothing of ours in the middle.
        orbit.buttons.open = open;
        (0..20).for_each(|_| drop(turn(&mut orbit, &arrived, None, true)));
        assert!(up().iter().all(|k| !k.contains("WheelMenu") && !k.contains("QmBefore")), "{:?}", up());
        orbit.buttons.reset_because("the next");
        (0..20).for_each(|_| drop(turn(&mut orbit, snap, Some(worn), in_game)));
    }
}

/// Batch 1295, the owner: "the quick menu overlay shouldn't wait to have the avatar appear to be available". With no avatar worn our own Quick Menu and
/// wheel are there from the first turn. And with N4N0 round neither of VRChat's menus (batch 1304: the watch alone), a menu button opens nothing of ours, and
/// what asks for the menu by itself (the watch, the wake word) opens it wherever the person is: outside, with the row our Quick Menu had, over another
/// game (whose button stays its own), in an instance, or as soon as VRChat has one on its screen.
#[cfg(windows)]
#[test]
fn the_one_menu_answers_wherever_the_person_is_with_no_avatar_worn() {
    use super::super::before::Worn;
    use super::super::panels::Sheet;
    use super::super::standalone::Ask;
    use crate::overlay::floating::screen::stand_in;
    use crate::overlay::worlds::PaneAsk;
    use orbiters_core::locks::Locked;
    const KEY: &str = "cc.orbiters.test.menu-alone";
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, KEY, backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running) = (true, true, false);
    snap.settings.orbit.closing = orbiters_core::settings::ClosingEffect::None;
    snap.settings.avatar_in_vr = false;
    let both = Arc::new(snap.clone());
    (snap.settings.orbit.wheel, snap.settings.orbit.quick_menu, snap.settings.orbit.camera_tiles) = (false, false, false);
    assert!(!snap.settings.orbit.any(), "nothing of ours round VRChat's menus");
    let outside = Arc::new(snap.clone());
    snap.vrchat.running = true;
    snap.vrchat.world.in_world = true;
    let vrchat = Arc::new(snap);
    let nobody = Worn { avatar: false, mirror: false, trackers: false, calibrating: false };
    let mut turn = |orbit: &mut OrbitVr, snap: &Arc<Snapshot>, before: Option<Worn>, elsewhere: bool, in_game: bool| {
        orbit.update(Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap,
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere,
            in_game,
            before,
            mirror: None,
            frame: 1.0 / 90.0,
            game_frame: None,
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        });
        std::thread::sleep(Duration::from_millis(5));
    };
    let controls = vr::stand_in::controls();
    let up = |part: &str| controls.overlays().into_iter().any(|(key, shown, _)| shown && key.starts_with(KEY) && key.contains(part));
    // The menu buttons, from the first turn.
    turn(&mut orbit, &both, Some(nobody), false, false);
    for (open, part) in [(Open::QuickMenu(1), "QmBefore"), (Open::Wheel(0), "WheelMenu")] {
        orbit.buttons.open = open;
        let until = Instant::now() + Duration::from_secs(20);
        while !up(part) {
            assert!(Instant::now() < until, "{open:?} never came up");
            turn(&mut orbit, &both, Some(nobody), false, false);
        }
        assert_eq!(orbit.buttons.open(), open);
        orbit.buttons.open = Open::Closed;
        let until = Instant::now() + Duration::from_secs(3);
        while up("") {
            assert!(Instant::now() < until, "{open:?} stays once closed");
            turn(&mut orbit, &both, Some(nobody), false, false);
        }
        // Switched off, neither.
        orbit.buttons.open = open;
        (0..5).for_each(|_| turn(&mut orbit, &outside, Some(nobody), false, false));
        assert!(orbit.buttons.open() == Open::Closed && !up(""), "{open:?} is off");
    }
    // Asked for by itself.
    for (place, snap, before, elsewhere, in_game) in [
        ("outside", &outside, Some(nobody), false, false),
        ("over another game", &outside, Some(nobody), true, false),
        ("in an instance", &vrchat, None, false, true),
    ] {
        if elsewhere {
            orbit.buttons.open = Open::QuickMenu(0);
            (0..5).for_each(|_| turn(&mut orbit, snap, before, elsewhere, in_game));
            assert!(orbit.buttons.open() == Open::Closed && !up(""), "another game's button opens nothing of ours");
        }
        orbit.ask_standalone(Ask::Toggle);
        let until = Instant::now() + Duration::from_secs(20);
        while !(orbit.stands_open() && up("SheetBack")) {
            assert!(Instant::now() < until, "{place}: asked for, it never came up");
            turn(&mut orbit, snap, before, elsewhere, in_game);
        }
        assert!(orbit.panels.stands_alone, "{place}: the service hears that it is up");
        if before.is_some() {
            let until = Instant::now() + Duration::from_secs(20);
            while !up("QmBefore") {
                assert!(Instant::now() < until, "{place}: no mirror, no VR settings under it");
                turn(&mut orbit, snap, before, elsewhere, in_game);
            }
        } else {
            assert!(!up("QmBefore"), "{place}: VRChat has its own mirrors");
        }
        if elsewhere {
            orbit.buttons.open = Open::Wheel(0);
            (0..5).for_each(|_| turn(&mut orbit, snap, before, elsewhere, in_game));
            assert!(orbit.buttons.open() == Open::Closed && orbit.stands_open(), "with ours up neither");
        }
        orbit.ask_standalone(Ask::Toggle);
        let until = Instant::now() + Duration::from_secs(3);
        while orbit.stands_open() || up("") {
            assert!(Instant::now() < until, "{place}: asked again, it stays");
            turn(&mut orbit, snap, before, elsewhere, in_game);
        }
        assert!(!orbit.panels.stands_alone, "{place}: the service hears that it is gone");
    }
    // VRChat has nothing on its screen yet: it opens as soon as it has. Asked for twice meanwhile, it does not.
    for (asks, opens) in [(1, true), (2, false)] {
        (0..asks).for_each(|_| orbit.ask_standalone(Ask::Toggle));
        (0..5).for_each(|_| turn(&mut orbit, &vrchat, None, false, false));
        assert!(!orbit.stands_open());
        (0..5).for_each(|_| turn(&mut orbit, &vrchat, None, false, true));
        assert_eq!(orbit.stands_open(), opens, "asked for {asks} times");
    }
    // A page asked for from beside a small 3D view: the menu is up on it, and what is open already goes there.
    for _ in 0..2 {
        orbit.ask_page(PaneAsk::World { id: "wrld_00000000-0000-0000-0000-000000000001".into(), name: "A world".into(), join: false });
        (0..5).for_each(|_| turn(&mut orbit, &vrchat, None, false, true));
        assert!(orbit.stands_open() && orbit.panels.sheet_open() && !matches!(orbit.panels.facts.sheet, None | Some(Sheet::All | Sheet::Launcher)), "{:?}", orbit.panels.facts.sheet);
    }
}

/// Batch 1304, "check which overlays we want showing": each of the eight ways of having N4N0 round the wheel, round the Quick Menu and on the wrist, in an
/// instance and before one. What is on shows, what is off does not, with neither menu on VRChat's are not even followed; and what the watch
/// asks for opens in every one of them.
#[cfg(windows)]
#[test]
fn each_of_the_eight_ways_shows_exactly_what_is_on_in_the_headset() {
    use super::super::before::Worn;
    use super::super::standalone::Ask;
    use crate::overlay::floating::screen::stand_in;
    use orbiters_core::locks::Locked;
    const KEY: &str = "cc.orbiters.test.eight";
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, KEY, backend.clone()).unwrap();
    let mut presenter = Presenter { gpu: None, adapter: None, retry: None, refusals: 0 };
    let mut actions = Actions::unavailable_for_tests();
    let mut base = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (base.steamvr.running, base.steamvr.overlay, base.vrchat.running, base.vrchat.world.in_world) = (true, true, true, true);
    let snap_of = |settings: &orbiters_core::settings::Settings| {
        let mut snap = base.clone();
        snap.settings.orbit = orbiters_core::settings::OrbitSettings { closing: orbiters_core::settings::ClosingEffect::None, ..settings.orbit };
        snap.settings.floating = settings.floating.clone();
        snap
    };
    let nobody = Worn { avatar: false, mirror: false, trackers: false, calibrating: false };
    let mut turn = |orbit: &mut OrbitVr, snap: &Arc<Snapshot>, before: Option<Worn>| {
        orbit.update(Cx {
            overlay: &overlay,
            steamvr: &steamvr,
            presenter: &mut presenter,
            snap,
            backend: &backend,
            actions: &mut actions,
            input_read: false,
            pads: &mut None,
            dashboard: false,
            elsewhere: false,
            in_game: before.is_none(),
            before,
            mirror: None,
            frame: 1.0 / 90.0,
            game_frame: None,
            world_status: Default::default(),
            prediction: 0.0,
            vsync: None,
        });
        std::thread::sleep(Duration::from_millis(5));
    };
    let controls = vr::stand_in::controls();
    let up = |part: &str| controls.overlays().into_iter().any(|(key, shown, _)| shown && key.starts_with(KEY) && key.contains(part));
    for (on, settings) in crate::where_shown::eight() {
        let snap = Arc::new(snap_of(&settings));
        for before in [None, Some(nobody)] {
            // Another place: whatever was up is gone.
            (0..3).for_each(|_| turn(&mut orbit, &snap, before));
            for (open, on, part) in [(Open::QuickMenu(1), on[1], if before.is_some() { "QmBefore" } else { "WingWorlds" }), (Open::Wheel(0), on[0], if before.is_some() { "WheelMenu" } else { "WheelWorlds" })] {
                orbit.buttons.open = open;
                if on {
                    let until = Instant::now() + Duration::from_secs(20);
                    while !up(part) {
                        assert!(Instant::now() < until, "{open:?} never showed: {:?}, before {before:?}", snap.settings.orbit);
                        turn(&mut orbit, &snap, before);
                    }
                } else {
                    for _ in 0..6 {
                        turn(&mut orbit, &snap, before);
                        assert!(!up(""), "{open:?} shows, before {before:?}");
                    }
                    // With neither, nothing is followed at all; our own never opens where it is off.
                    if before.is_some() || !settings.orbit.any_in_vr() {
                        assert_eq!(orbit.buttons.open(), Open::Closed, "before {before:?}");
                    }
                }
                orbit.buttons.open = Open::Closed;
                let until = Instant::now() + Duration::from_secs(3);
                while up("") {
                    assert!(Instant::now() < until, "{open:?} stays once closed");
                    turn(&mut orbit, &snap, before);
                }
            }
            for open in [true, false] {
                orbit.ask_standalone(Ask::Toggle);
                let until = Instant::now() + Duration::from_secs(20);
                while orbit.stands_open() != open || up("SheetBack") != open {
                    assert!(Instant::now() < until, "{on:?}, before {before:?}: the watch's menu, {open}");
                    turn(&mut orbit, &snap, before);
                }
            }
        }
    }

    // The page where they are chosen, on the very menu that is switched off there: it goes on by itself, with the switch to turn it back on.
    let all = Arc::new(snap_of(&Default::default()));
    let none = Arc::new(snap_of(&crate::where_shown::eight().next().unwrap().1));
    for open in [Open::QuickMenu(1), Open::Wheel(0)] {
        // (Arrived in the instance first: that closes what was up before it.)
        (0..3).for_each(|_| turn(&mut orbit, &all, None));
        orbit.buttons.open = open;
        (0..3).for_each(|_| turn(&mut orbit, &all, None));
        assert!(orbit.panels.open_menu().is_some() && !orbit.stands_open());
        orbit.panels.open_menus_choice(&all);
        (0..3).for_each(|_| turn(&mut orbit, &all, None));
        assert!(orbit.panels.chooses_menus());
        (0..5).for_each(|_| turn(&mut orbit, &none, None));
        assert!(orbit.stands_open() && orbit.panels.chooses_menus(), "{open:?}: the page went with its menu");
        orbit.ask_standalone(Ask::Toggle);
        (0..5).for_each(|_| turn(&mut orbit, &none, None));
        assert!(!orbit.stands_open());
        // Nothing of it is left for the next opening.
        orbit.ask_standalone(Ask::Toggle);
        (0..5).for_each(|_| turn(&mut orbit, &none, None));
        assert!(orbit.stands_open() && !orbit.panels.chooses_menus());
        orbit.ask_standalone(Ask::Toggle);
        (0..5).for_each(|_| turn(&mut orbit, &none, None));
    }

    // VRChat's camera has a switch of its own: its tools follow it with nothing round the menus, and are let go once it closes.
    let mut camera = (*none).clone();
    for (tiles, said, followed) in [(true, Some(true), Some(true)), (true, Some(false), Some(false)), (true, Some(false), Some(false)), (false, Some(true), Some(false))] {
        (camera.settings.orbit.camera_tiles, camera.camera_open_said) = (tiles, said);
        let snap = Arc::new(camera.clone());
        (0..3).for_each(|_| turn(&mut orbit, &snap, None));
        assert_eq!(orbit.camera_was, followed, "tiles {tiles}, VRChat says {said:?}");
    }
}
