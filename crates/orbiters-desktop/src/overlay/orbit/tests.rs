#[allow(unused_imports)]
use super::*;

use super::*;

/// Enzo: "when I grab a tile to scroll down, it just opens it".
#[test]
fn a_press_that_moves_scrolls_and_one_that_stays_presses() {
    let t = Instant::now();
    let mut drag = Drag::new(100.0, Some(Action::Pictures), false);
    assert_eq!(drag.follow(300.0, 1000.0, 532.0, true, t), None, "where it starts");
    assert_eq!(drag.follow(305.0, 1000.0, 532.0, true, t), None, "a hand's shake is still a press");
    assert!(!drag.moved);
    assert_eq!(drag.follow(250.0, 1000.0, 532.0, true, t), Some(150.0), "up the page, on down the list");
    assert!(drag.moved);
    assert_eq!(drag.follow(305.0, 1000.0, 532.0, true, t), Some(95.0), "moved once, a drag for good");
    assert_eq!(drag.follow(900.0, 1000.0, 532.0, false, t), Some(0.0), "with no give, not past the top");
    assert!(drag.follow(900.0, 1000.0, 532.0, true, t).unwrap() < 0.0, "with it, a little past the top");
}

/// Round 6, seen in the game: the newest capture was asked for twice, as a capture and as the newest of all, and the list
/// coming again then lost what had been read of it, for good: blank tiles, in the gallery too.
#[test]
fn the_newest_pictures_are_asked_for_once_and_stay_when_the_list_comes_again() {
    let list = || vec![listed("a", true, true), listed("b", true, true), listed("c", false, false)];
    let mut recents = Recents { loaded: list(), seen: Some((0, 0)), ..Default::default() };
    recents.keep_the_newest();
    let mut once = recents.asked.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), recents.asked.len(), "{:?}", recents.asked);
    assert!(once.contains(&0) && once.contains(&1));
    recents.loaded[0].image = Some(ColorImage::from_rgb([1, 1], &[0, 0, 0]).into());
    // The same one twice, however it came: what was read stays.
    recents.asked.push(0);
    let (tx, rx) = mpsc::channel();
    recents.rx = Some(rx);
    tx.send(list()).unwrap();
    assert!(recents.follow((0, 0), std::path::Path::new(""), &[], None));
    assert!(recents.loaded[0].image.is_some());
    assert!(recents.loaded[0].asked);
}

/// A set of one place's captures, open, when the list is read again with another name for that place (the visit history learned it, VRChat renamed the world): what it held
/// is still in it, and it goes by the new name. It emptied until Back and opening it again (the second review of `window-quick`, F2).
#[test]
fn an_open_set_keeps_its_captures_when_its_place_is_renamed() {
    use panels::GalleryFilter;
    fn renamed(_: &std::path::Path, _: &[PathBuf]) -> Vec<LoadedRecent> {
        let mut list = vec![listed("cap-1", true, true), listed("cap-2", true, true), listed("elsewhere", true, true)];
        list[0].title = "B".into();
        list[1].title = "B".into();
        list
    }
    let layout = Default::default();
    let mut first = vec![listed("cap-1", true, true), listed("cap-2", true, true), listed("elsewhere", true, true)];
    first[0].title = "A".into();
    first[1].title = "A".into();
    let mut recents = Recents { loaded: first, seen: Some((0, 0)), lister: Some(renamed), ..Default::default() };
    recents.arrange(GalleryFilter::All, layout, None);
    assert_eq!(recents.shown.iter().map(|r| r.count).collect::<Vec<_>>(), [2, 1], "one tile for the two of A");
    // Opened, as a press on that tile does.
    recents.set_members = recents.loaded.iter().filter(|l| l.at == Some(0)).map(|l| l.key.clone()).collect();
    recents.set = Some("A".into());
    recents.arrange(GalleryFilter::All, layout, None);
    assert_eq!(recents.shown.len(), 2, "the set, opened");
    // The library changed: the list is read again, and the place has another name in it.
    let began = Instant::now();
    while !recents.follow((1, 0), std::path::Path::new(""), &[], None) {
        assert!(began.elapsed() < Duration::from_secs(10), "the list never came");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(recents.arrange(GalleryFilter::All, layout, None));
    assert_eq!(recents.shown.iter().map(|r| r.dir.clone()).collect::<Vec<_>>(), [PathBuf::from("cap-1"), PathBuf::from("cap-2")], "both are still in it, and nothing else");
    assert_eq!(recents.set.as_deref(), Some("B"), "and it goes by the new name");
    assert_eq!(recents.shown.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["B", "B"]);
}

fn listed(key: &str, session: bool, has_view: bool) -> LoadedRecent {
    let path = PathBuf::from(key);
    LoadedRecent {
        source: if session { crate::worlds::Picture::Session(path.clone()) } else { crate::worlds::Picture::Shot { path: path.clone(), size: 1, width: 560 } },
        key: path,
        world_id: String::new(),
        title: key.into(),
        image: None,
        asked: false,
        has_view,
        session,
        picture: session,
        video: None,
        taken: 0,
        modified: 0,
        aspect: 16.0 / 9.0,
        at: None,
    }
}

/// Enzo: "a general gallery with all the vrchat pictures and 3D captures shown together (we can have a filter to only show the 3D ones)".
#[test]
fn the_gallery_shows_all_or_the_captures_and_tiles_keep_to_what_they_are() {
    use panels::{GalleryFilter, RecentKind};
    let layout = Default::default();
    let mut recents = Recents { loaded: vec![listed("a.png", false, false), listed("cap", true, true), listed("b.png", false, false), listed("raw", true, false)], ..Default::default() };
    assert!(recents.arrange(GalleryFilter::All, layout, None));
    assert!(!recents.arrange(GalleryFilter::All, layout, None), "nothing changed: the same tiles");
    assert_eq!(recents.shown.iter().map(|r| r.kind).collect::<Vec<_>>(), [RecentKind::Picture, RecentKind::Capture, RecentKind::Picture, RecentKind::NoView]);
    assert!(recents.arrange(GalleryFilter::Captures, layout, None));
    assert_eq!(recents.shown.iter().map(|r| r.kind).collect::<Vec<_>>(), [RecentKind::Capture], "a recording with no 3D yet is not in Only 3D");
    // A tile's number is its place among those shown.
    assert_eq!(recents.tile(0).unwrap().key, PathBuf::from("cap"));
    assert!(recents.tile(1).is_none());

    // Picking a picture for a VRChat invite filters out 3D captures and unsupported files BEFORE showing.
    let mut pick_list = Recents {
        loaded: vec![listed("photo1.png", false, false), listed("cap3d", true, true), listed("bad.gif", false, false), listed("photo2.jpg", false, false)],
        ..Default::default()
    };
    let invite_plus = crate::controller::invite_picture::PickRule { send: crate::controller::invite_picture::SendKind::Invite, vrchat_plus: true, friend_has_orbiters: false };
    assert!(pick_list.arrange(GalleryFilter::All, layout, Some(invite_plus)));
    assert_eq!(pick_list.shown.iter().map(|r| r.dir.clone()).collect::<Vec<_>>(), [PathBuf::from("photo1.png"), PathBuf::from("photo2.jpg")]);
    // Orbiters message or without VRChat Plus: picker shows nothing.
    let orb_msg = crate::controller::invite_picture::PickRule { send: crate::controller::invite_picture::SendKind::OrbitersMessage, vrchat_plus: true, friend_has_orbiters: true };
    assert!(pick_list.arrange(GalleryFilter::All, layout, Some(orb_msg)));
    assert!(pick_list.shown.is_empty());
}

#[test]
fn pictures_far_from_the_page_are_let_go_and_no_longer_asked_for() {
    let mut recents = Recents { loaded: (0..10).map(|i| listed(&format!("{i}.png"), false, false)).collect(), ..Default::default() };
    recents.arrange(panels::GalleryFilter::All, Default::default(), None);
    // None is read here: the readers wait on an empty queue once they have taken what they could not read.
    recents.ask(0, 3);
    assert_eq!(recents.asked.len(), 4);
    recents.ask(0, 3);
    assert_eq!(recents.asked.len(), 4, "asked once");
    recents.keep(2, 9);
    assert_eq!(recents.asked.len(), 2);
    assert!(!recents.loaded[0].asked && recents.loaded[3].asked);
    // Left: all goes.
    recents.keep(1, 0);
    assert!(recents.asked.is_empty());
}

/// Batch 1233: the Media page opened again over empty tiles for some frames, its pictures read from the disk once more: those it opens with
/// stay when it is left, when it is scrolled far down, and while All tools shows.
#[test]
fn the_gallery_s_first_pictures_stay_when_it_is_left() {
    let mut recents = Recents { loaded: (0..100).map(|i| listed(&format!("{i}.png"), false, false)).collect(), ..Default::default() };
    recents.arrange(panels::GalleryFilter::All, Default::default(), None);
    let tiles = recents.shown_index.len();
    recents.ask(0, tiles);
    for r in &mut recents.loaded {
        r.image = Some(ColorImage::from_rgb([1, 1], &[9, 9, 9]).into());
    }
    let top = |r: &Recents| (0..TOP_TILES).all(|n| r.tile(n).is_some_and(|t| t.image.is_some()));
    recents.keep_with_top(80, 90);
    assert!(top(&recents), "scrolled far down");
    assert!(recents.tile(85).unwrap().image.is_some() && recents.tile(40).unwrap().image.is_none());
    recents.rest();
    assert!(top(&recents), "left");
    assert!(recents.tile(85).unwrap().image.is_none(), "and no other");
    recents.keep_the_newest();
    assert!(top(&recents), "All tools");
}

#[test]
#[ignore = "reads a real session: ORBIT_SESSION=<its folder>"]
fn a_real_session_reads_for_the_3d_view() {
    let dir = PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
    let progress = super::super::worlds::catalog::Progress::default();
    let t = Instant::now();
    let capture = super::super::worlds::catalog::read_local(&dir, &progress).unwrap();
    println!("{} splats in {:?}; eye {:?} ground {} sky {} farthest {}", capture.gaussians.len(), t.elapsed(), capture.view.eye(), capture.view.ground(), capture.sky.is_some(), capture.farthest());
    assert!(capture.gaussians.len() > 1000);
    // Its start eye is where there are splats, as the distance sort says.
    assert!(capture.within(30.0) > capture.gaussians.len() / 4);
}

/// Enzo: "a bouncing / elastic effect when reaching the limit (top or bottom) or trying to scroll up when we're already all the way up".
#[test]
fn a_list_gives_at_its_ends_and_comes_back() {
    // Under the hand: all of it within its ends, less and less past them, and never far.
    // (Apple's rubber band, in a view as long as the Instances sheet's list: Enzo, "the apple like scroll stretch / bounce")
    let rubber_band = |wanted: f32, max: f32| elastic::band(wanted, max, 532.0);
    assert_eq!(rubber_band(500.0, 1000.0), 500.0);
    assert!(rubber_band(-40.0, 1000.0) < 0.0 && rubber_band(-40.0, 1000.0) > -40.0);
    assert!(rubber_band(1040.0, 1000.0) > 1000.0 && rubber_band(1040.0, 1000.0) < 1040.0);
    assert!(rubber_band(-4000.0, 1000.0) > -532.0, "never as far as the list's view is long");
    assert!(rubber_band(-400.0, 1000.0) < rubber_band(-200.0, 1000.0), "the further, the further");
    // A list that does not scroll gives too.
    assert!(rubber_band(-40.0, 0.0) < 0.0 && rubber_band(40.0, 0.0) > 0.0);
    let run = |mut x: f32, mut v: f32, max: f32, elastic: bool| {
        let (mut to, mut furthest) = (x.clamp(0.0, max), x);
        for _ in 0..600 {
            (x, v, to) = scroll_step(x, v, to, max, 1.0 / 90.0, elastic);
            if (x - max / 2.0).abs() > (furthest - max / 2.0).abs() {
                furthest = x;
            }
        }
        (x, v, furthest)
    };
    // Let go past the top, it comes back and rests at the very top, and not beyond it into the list.
    let (x, v, _) = run(-60.0, 0.0, 1000.0, true);
    assert_eq!((x, v), (0.0, 0.0));
    let (x, v, _) = run(1060.0, 0.0, 1000.0, true);
    assert_eq!((x, v), (1000.0, 0.0));
    // Thrown at its end, it runs past by something to see, and not by much, and comes to rest there.
    let (x, v, furthest) = run(900.0, 4000.0, 1000.0, true);
    assert_eq!((x, v), (1000.0, 0.0));
    assert!(furthest > 1015.0 && furthest < 1080.0, "{furthest}");
    let (x, _, furthest) = run(100.0, -4000.0, 1000.0, true);
    assert_eq!(x, 0.0);
    assert!(furthest < -15.0 && furthest > -80.0, "{furthest}");
    // Thrown with room, it slows and stops inside.
    let (x, v, furthest) = run(0.0, 900.0, 5000.0, true);
    assert_eq!(v, 0.0);
    assert!(x > 200.0 && x < 500.0 && furthest >= 0.0, "{x}");
    // With Reduce motion, no give at all.
    let (x, _, furthest) = run(900.0, 4000.0, 1000.0, false);
    assert_eq!(x, 1000.0);
    assert!(furthest <= 1000.0);
    // At rest nothing moves, and its wheel still glides.
    assert_eq!(scroll_step(300.0, 0.0, 300.0, 1000.0, 1.0 / 90.0, true), (300.0, 0.0, 300.0));
    let (x, _, to) = scroll_step(300.0, 0.0, 500.0, 1000.0, 1.0 / 90.0, true);
    assert!(x > 300.0 && x < 500.0 && to == 500.0);
    // A slow frame does not fling it.
    let (x, _, _) = scroll_step(1100.0, 0.0, 1000.0, 1000.0, 0.2, true);
    assert!((1000.0..1100.0).contains(&x));
}

/// Enzo: "be able to throw the scrolling so we can go faster".
#[test]
fn a_list_let_go_while_moving_is_thrown_and_one_let_go_at_rest_is_not() {
    let t = Instant::now();
    let at = |ms: u64| t + Duration::from_millis(ms);
    let mut drag = Drag::new(0.0, None, false);
    drag.follow(500.0, 9000.0, 532.0, true, at(0));
    for (i, ms) in (10..=100).step_by(10).enumerate() {
        drag.follow(500.0 - 20.0 * (i as f32 + 1.0), 9000.0, 532.0, true, at(ms));
    }
    let thrown = drag.throw(at(105));
    assert!(thrown > 1000.0, "down the list, about 2000 a second: {thrown}");
    // Held still a moment before letting go: nothing.
    assert_eq!(drag.throw(at(400)), 0.0);
    // A press that never moved, or the bar: nothing.
    assert_eq!(Drag::new(0.0, None, false).throw(at(0)), 0.0);
    let mut bar = Drag::new(0.0, None, true);
    bar.measure(0.0, at(0));
    bar.measure(800.0, at(50));
    assert_eq!(bar.throw(at(60)), 0.0);
}

#[test]
fn where_the_person_was_is_a_row_for_each_world_the_last_time_first() {
    use orbiters_n4n0_core::menu::InstanceRow;
    let row = |world: &str, id: &str, instance: &str, at: u64| InstanceRow { location: format!("wrld_{id}:{instance}~region(eu)"), world: world.into(), at };
    let now = 100_000;
    let rows = [row("Rain", "a", "1", now - 300), row("Sky", "b", "2", now - 600), row("Rain", "a", "3", now - 1320), row("", "c", "4", now - 7200)];
    let worlds = visited_worlds(&rows, now, &HashMap::new(), None, &|_| panels::VisitStar::None);
    assert_eq!(worlds.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Rain", "Sky", "A world"]);
    assert!(worlds[0].location.contains(":1~"), "the invite goes to the last time");
    assert_eq!(worlds[0].earlier.len(), 1, "the time before is a choice of its own");
    assert!(worlds[0].earlier[0].0.contains(":3~"));
    assert!(worlds[0].line.contains("EU") || worlds[0].line.contains("eu"), "{}", worlds[0].line);
    // All of them: the sheet scrolls.
    let many: Vec<InstanceRow> = (0..120).map(|i| row("W", &i.to_string(), "1", now - i)).collect();
    assert_eq!(visited_worlds(&many, now, &HashMap::new(), None, &|_| panels::VisitStar::None).len(), 120);
}

/// Batch 1233: a row's picture was asked for once and its number kept, while the set of pictures let go of the ones not asked for lately: after
/// a look at more worlds than are kept, every previous instance drew a texture that was gone.
#[test]
fn a_row_s_picture_is_the_one_there_is_now() {
    let ctx = egui::Context::default();
    let load = |n: u8| ctx.load_texture(format!("w{n}"), ColorImage::filled([4, 4], egui::Color32::from_gray(n)), egui::TextureOptions::LINEAR); // i18n: not shown (a test)
    let mut kept = HashMap::new();
    let first = load(1);
    assert!(picture_now(&mut kept, "wrld_a", Some(first.id())));
    assert!(!picture_now(&mut kept, "wrld_a", Some(first.id())), "the same: nothing to paint");
    drop(first);
    assert!(picture_now(&mut kept, "wrld_a", None), "gone: read again, and no dead number meanwhile");
    assert!(kept.is_empty());
    let again = load(2);
    assert!(picture_now(&mut kept, "wrld_a", Some(again.id())));
    assert_eq!(kept.get("wrld_a"), Some(&again.id()));
}

#[test]
fn the_end_of_a_flight_is_said_either_way() {
    assert_eq!(flight_words(None, true, None, None).0, "3D picture saved");
    let failed = flight_words(Some("no frames"), false, None, None);
    assert!(failed.0.contains("stopped") && failed.1 == "no frames");
    // How far the person went: said past 5 cm, or when VRChat saw the avatar go; a little sway is not.
    let moved = |m: f32, walked| Some(pose_timer::Moved { most_m: m, walked });
    assert_eq!(flight_words(None, true, None, moved(0.02, false)).0, "3D picture saved");
    assert_eq!(flight_words(None, true, None, moved(0.123, false)).0, "3D picture saved, but you moved 12 cm");
    assert!(flight_words(None, true, None, moved(0.123, false)).1.contains("press 3D of people again"));
    assert_eq!(flight_words(None, true, None, moved(0.0, true)).0, "3D picture saved, but you moved");
    assert!(flight_words(Some("no frames"), false, None, moved(0.3, true)).0.contains("stopped"), "what stopped it goes first");
    // A warning during a picture that was saved stopped nothing.
    assert_eq!(flight_words(Some("little depth"), true, None, None), ("3D picture saved".to_string(), "little depth".to_string()));
    // Nothing in it: not saved, and why.
    let why = crate::state::NoStrip::MaskOff;
    assert_eq!(flight_words(None, false, Some(why), moved(0.3, true)), ("The 3D picture stopped".to_string(), why.message().to_string()));
    assert_eq!(flight_words(None, false, None, None).0, "The 3D picture stopped", "ended before its first frame");
}

#[test]
fn with_no_menu_up_the_pill_says_what_a_picture_is_doing_and_otherwise_nothing() {
    use orbiters_n4n0::status::PhotoWait;
    let mut snap = Snapshot::new(Default::default());
    assert_eq!(away_words(&snap, &None, None), None, "nothing to say: nothing shows");
    snap.n4n0.photo_wait = Some(PhotoWait::Camera);
    assert!(away_words(&snap, &None, None).unwrap().1.contains("Stream Camera"));
    snap.n4n0.photo_wait = Some(PhotoWait::Move);
    assert!(away_words(&snap, &None, None).unwrap().0.contains("Move VRChat's camera"));
    // What stopped it goes before waiting; a countdown goes before anything.
    let note = Some(("a".to_string(), "b".to_string()));
    assert_eq!(away_words(&snap, &note, None).unwrap().0, "a");
    snap.n4n0.photo_countdown = Some(3);
    assert_eq!(away_words(&snap, &note, None).unwrap().0, "3D picture in 3");
}

#[test]
fn a_picture_that_cannot_start_says_why_for_a_moment() {
    let t0 = Instant::now();
    let mut note = PictureNote::default();
    let closed = |n| Some((n, orbiters_n4n0::platform::CAMERA_CLOSED.to_string()));
    // What was said before these panels came up is not repeated.
    assert_eq!(note.follow(&closed(3), t0), None);
    assert_eq!(note.follow(&closed(3), t0 + Duration::from_secs(60)), None);
    // A press, the service refuses: said at once, with the way out.
    let said = note.follow(&closed(4), t0).expect("a change").expect("words");
    assert!(said.0.contains("camera") && said.1.contains("Stream Camera"), "{said:?}");
    assert_eq!(note.follow(&closed(4), t0 + Duration::from_secs(1)), None, "said once");
    // Then it goes by itself, and only once.
    assert_eq!(note.follow(&closed(4), t0 + NOTE_FOR), Some(None));
    assert_eq!(note.follow(&closed(4), t0 + NOTE_FOR + Duration::from_secs(1)), None);
    // Another reason says itself.
    let said = note.follow(&Some((5, "Your avatar is in it".into())), t0).expect("a change").expect("words");
    assert_eq!(said.1, "Your avatar is in it");
}

#[test]
fn a_part_comes_on_a_spring_and_settles_home() {
    let mut a = Appear::new(0, true);
    assert_eq!(a.position(), 0.0);
    let (mut most, mut t) = (0.0f32, 0.0);
    while !a.settled() && t < 2.0 {
        a.step(1.0 / 60.0);
        most = most.max(a.position());
        t += 1.0 / 60.0;
    }
    assert!(a.settled() && t < 0.8, "settled in {t} s");
    assert!(most > 1.0 && most < 1.12, "a little past its place: {most}");
    assert_eq!(a.position(), 1.0);
}

/// A sheet out of what opened it: no bounce on what is read, small at first about the press, home within the budget of 22 frames at 72 Hz.
#[test]
fn a_sheet_comes_out_of_what_opened_it_without_a_bounce_within_the_budget() {
    for hz in [60.0, 72.0, 90.0, 120.0] {
        let mut a = Appear::out_of(pos2(-300.0, 40.0), pos2(0.0, 0.0));
        let (morph, size) = a.morph().expect("on its way");
        assert_eq!((morph.from, size), (pos2(-300.0, 40.0), MORPH_FROM));
        assert!((morph.way() - vec2(300.0, -40.0).normalized()).length() < 1e-5, "towards the sheet's middle");
        let (mut most, mut frames, mut last) = (0.0f32, 0, 0.0f32);
        while !a.settled() && frames < 200 {
            a.step(1.0 / hz);
            frames += 1;
            assert!(a.position >= last - 1e-6, "{hz} Hz: never back");
            (most, last) = (most.max(a.position), a.position);
        }
        assert!(frames as f32 / hz <= 22.0 / 72.0, "{hz} Hz: at rest after {frames} frames");
        assert!(most <= 1.0, "{hz} Hz: never past its place: {most}");
        assert_eq!((a.morph(), a.position(), a.alpha()), (None, 1.0, 1.0), "at rest it is a part as any other");
    }
    assert_eq!(Morph { from: pos2(3.0, 4.0), to: pos2(3.0, 4.0) }.way(), Vec2::ZERO, "pressed at the sheet's own middle: it only grows");
}

#[test]
fn parts_start_one_after_another_and_at_once_with_less_motion() {
    let mut later = Appear::new(5, true);
    later.step(0.016);
    assert_eq!(later.position(), 0.0, "its turn has not come");
    assert!(Appear::new(3, false).settled());
    assert_eq!(Appear::new(3, false).alpha(), 1.0);
}

#[test]
fn a_long_turn_does_not_blow_the_spring_up() {
    let mut a = Appear::new(0, true);
    for _ in 0..60 {
        a.step(1.0);
        assert!(a.position().is_finite() && a.position() < 1.3);
    }
    assert!(a.settled());
}

#[test]
fn a_second_ring_blooms_stays_while_pointed_at_and_goes_a_moment_after() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut b = Bloom::default();
    assert_eq!(b.step(Some(Zone::WheelWorlds), at(0)), None, "a cell that does not bloom");
    assert_eq!(b.step(Some(Zone::WheelPictures), at(10)), Some(Group::Pictures), "at once");
    assert_eq!(b.step(Some(Zone::BloomWorld), at(100)), Some(Group::Pictures), "on its cells");
    // Crossing the gap between two cells does not close it.
    assert_eq!(b.step(None, at(200)), Some(Group::Pictures));
    assert_eq!(b.step(Some(Zone::BloomPeople), at(300)), Some(Group::Pictures));
    assert_eq!(b.step(None, at(400)), Some(Group::Pictures));
    assert_eq!(b.step(None, at(400) + BLOOM_GRACE), None, "gone");
    // Another cell that blooms takes over at once.
    assert_eq!(b.step(Some(Zone::WheelPictures), at(2000)), Some(Group::Pictures));
    assert_eq!(b.step(Some(Zone::WheelPlaying), at(2100)), Some(Group::Playing));
}

#[test]
fn how_long_ago_reads_in_a_word() {
    assert_eq!(ago(10), "just now");
    assert_eq!(ago(600), "10 min ago");
    assert_eq!(ago(7200), "2 h ago");
    assert_eq!(ago(200_000), "2 d ago");
}

#[test]
fn evict_idle_caches_releases_rested_panels_and_shared_ctx_then_reopens_cleanly() {
    let snap = std::sync::Arc::new(crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]));
    let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, true);
    let places: Vec<Placed> = Zone::around(Around::QuickMenu).iter().map(|z| zones::in_units(*z)).collect();
    panels.takeover_place = Some(zones::in_units(Zone::Takeover));
    panels.back_place = Some(zones::in_units(Zone::SheetBack));
    panels.set_open(Some(Around::QuickMenu), places.clone(), &snap);
    panels.follow(&snap, 0);
    panels.paint(&snap, |_, _| {});
    assert!(panels.shell_ctx.is_some(), "small shell panels share one egui context");
    panels.open_sheet(Sheet::All, "All tools", &snap);
    panels.set_open(Some(Around::QuickMenu), places.clone(), &snap);
    panels.follow(&snap, 0);
    panels.paint(&snap, |_, _| {});
    // Close menus: parts move to `rested` cache.
    panels.set_open(None, Vec::new(), &snap);
    assert!(panels.resting().0 > 0, "closed panels rest briefly before eviction");
    // Idle eviction after menus stay closed: drops rested panels, stage caches, and shared ctx.
    panels.evict_idle_caches(false);
    assert_eq!(panels.resting(), (0, 0), "idle eviction releases all rested panels");
    assert!(panels.shell_ctx.is_none(), "idle eviction drops shared shell context");
    assert!(panels.stage.cache.is_empty() && panels.stage.retired.is_empty(), "idle eviction clears stage page caches");
    // Reopening after eviction rebuilds seamlessly and paints cleanly.
    panels.set_open(Some(Around::QuickMenu), places, &snap);
    panels.follow(&snap, 0);
    let mut painted = 0usize;
    panels.paint(&snap, |_, _| { painted += 1; });
    assert!(!panels.list.is_empty(), "reopening creates active QuickMenu parts");
    assert_eq!(painted, panels.list.len(), "reopening after eviction paints every active part cleanly");
    assert!(panels.shell_ctx.is_some(), "reopening recreates shared shell context lazily");
}

#[test]
fn optimized_mode_moves_and_looks_as_sharp_as_normal() {
    use orbiters_core::settings::{MenuRendering, Settings};
    let mut settings = Settings::default();
    settings.orbit.rendering = MenuRendering::Optimized;
    let snap_opt = std::sync::Arc::new(crate::screenshot::idle_snapshot(&settings, &[]));
    settings.orbit.rendering = MenuRendering::Normal;
    let snap_norm = std::sync::Arc::new(crate::screenshot::idle_snapshot(&settings, &[]));

    // Ensure thread-local state resets cleanly after test.
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            ground::set_optimized(false);
            ground::set_best(false);
        }
    }
    let _restore = Restore;

    ground::follow_settings(&snap_opt.settings);
    panels::set_style(&snap_opt.settings.orbit);
    assert!(ground::optimized());
    assert!(rests_for() >= Duration::from_secs(20), "a menu opened again shows at once");
    assert!(rests_hold() > 0 && pages_hold() < PAGES_HOLD);

    let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, true);
    let places: Vec<Placed> = Zone::around(Around::QuickMenu).iter().map(|z| zones::in_units(*z)).collect();
    panels.takeover_place = Some(zones::in_units(Zone::Takeover));
    panels.back_place = Some(zones::in_units(Zone::SheetBack));

    // Batch 1235, Enzo on the old Optimized: "super low frame rate and low resolution". The parts come in on their springs, at full density.
    panels.set_open(Some(Around::QuickMenu), places.clone(), &snap_opt);
    panels.follow(&snap_opt, 0);
    assert_eq!(panels.effective_sharp(), 2.0);
    assert!(panels.list.iter().any(|p| !p.appear.settled()), "Optimized opens with Normal's motion");
    panels.open_sheet(Sheet::Settings, "Settings", &snap_opt);
    let opt_px = panels.takeover.as_ref().unwrap().px;
    assert!(!panels.takeover.as_ref().unwrap().appear.settled(), "and so does a page");

    // Changing the mode live changes no size.
    panels.follow(&snap_norm, 0);
    assert!(!ground::optimized());
    assert_eq!(panels.effective_sharp(), 2.0);
    assert_eq!(panels.takeover.as_ref().unwrap().px, opt_px, "as many pixels in both");

    // Closed in Optimized: the parts rest for the next opening, as in Normal.
    panels.follow(&snap_opt, 0);
    assert_eq!(panels.takeover.as_ref().unwrap().px, opt_px);
    panels.set_open(None, Vec::new(), &snap_opt);
    assert!(panels.resting().0 > 0, "a menu closed and opened again is not made from nothing");
}

