#![cfg(test)]
#[allow(unused_imports)]
use super::*;

/// Round 17's judges: an opaque black box round the desktop wheel's rounded caption. What is painted for the caption is the rounded pill and nothing else: its
/// corners and the edge of its window are clear, at rest and pointed at, on a screen.
#[test]
fn the_wheels_caption_is_clear_outside_its_pill() {
    use crate::overlay::orbit::zones::Zone;
    let size = Zone::WheelCaption.units().size();
    let (w, h) = (size.x as u32, size.y as u32);
    let base = Facts { desktop: true, digits: true, ..Default::default() };
    let states = [
        Facts { hint: Some(("Hold Left Alt, then click a tool", "Or press its number, 1 to 6, from the top clockwise")), ..base.clone() },
        // A Mac's with the mouse its engine lets go.
        Facts { hint: Some(("Push past the wheel's edge to a tool", "Scroll one notch or rest on it to open it")), mac: true, ..base.clone() },
        Facts { hint: Some(("Push past the edge, or a number", "")), mac: true, ..base.clone() },
        Facts { hint: Some(("Hold Left Option, then click a tool", "Or press its number, 1 to 5, from the top clockwise")), mac: true, ..base.clone() },
        Facts { pointed: Some(Action::Pictures), ..base.clone() },
        base.clone(),
    ];
    for facts in states {
        let mut canvas = crate::overlay::Canvas::new(w, h);
        let pixels = canvas.paint(0.0, |p| paint(p, Zone::WheelCaption, size, &facts, None, None)).to_vec();
        let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1), (1, h / 2), (w - 2, h / 2)] {
            assert_eq!(alpha(x, y), 0, "{:?}: the caption's window is not clear at ({x}, {y})", facts.hint.map(|h| h.0).or(facts.pointed.map(|_| "pointed")));
        }
        // Something is painted: the pill.
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 200), "the pill shows");
    }
}

/// On a Mac nothing takes a 3D picture: the Pictures sheet shows the pictures and no button that takes one, and says so when pointed at; the sheet of settings has no row of
/// a headset's, its rows one under the other with nothing left between. Elsewhere both are as ever.
#[test]
fn a_mac_s_sheets_offer_nothing_it_cannot_do() {
    use crate::overlay::orbit::zones::Zone;
    let takes = |f: &Facts| sheet_items(Sheet::Pictures, f).iter().filter(|i| matches!(i.look, Look::Picture(_) | Look::Record | Look::AddKit)).count();
    for no_kit in [false, true] {
        assert!(takes(&Facts { no_kit, ..facts() }) >= 2);
        let mac = Facts { mac: true, no_kit, ..facts() };
        assert_eq!(takes(&mac), 0);
        assert!(sheet_items(Sheet::Pictures, &mac).iter().any(|i| matches!(i.look, Look::Filter(_))), "what it shows is still chosen");
    }
    let says = |f: &Facts| caption(Action::Pictures, f).expect("words").1;
    assert_ne!(says(&facts()), says(&Facts { mac: true, ..facts() }));
    // With an engine that gives VRChat's camera, all of it, as elsewhere.
    for no_kit in [false, true] {
        let mac = Facts { mac: true, mac_camera: true, no_kit, ..facts() };
        assert_eq!(takes(&mac), takes(&Facts { no_kit, ..facts() }));
        assert_eq!(says(&mac), says(&Facts { no_kit, ..facts() }));
    }
    let picks = |f: &Facts| sheet_items(Sheet::Settings, f);
    let (ours, theirs) = (picks(&facts()), picks(&Facts { mac: true, ..facts() }));
    let has = |list: &[Item], f: &dyn Fn(&Item) -> bool| list.iter().any(f);
    for gone in [&(|i: &Item| matches!(i.action, Action::Set(Pick::Motion(_)))) as &dyn Fn(&Item) -> bool, &|i: &Item| matches!(i.action, Action::Set(Pick::Sound(_))), &|i: &Item| i.look == Look::MicsOpen] {
        assert!(has(&ours, gone) && !has(&theirs, gone));
    }
    for kept in [&(|i: &Item| matches!(i.action, Action::Set(Pick::Layout(_)))) as &dyn Fn(&Item) -> bool, &|i: &Item| matches!(i.action, Action::Set(Pick::Language(_))), &|i: &Item| matches!(i.action, Action::Set(Pick::Hue))] {
        assert!(has(&ours, kept) && has(&theirs, kept));
    }
    for (n, a) in theirs.iter().enumerate() {
        assert!(theirs[n + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{:?} lies on another", a.look);
    }
    assert_eq!(theirs.iter().find(|i| i.action == Action::Set(Pick::Hue)).unwrap().rect.x_range(), hue_bar().x_range(), "the colour under the pointer is the bar's");
    // Around VRChat's menus: what takes pictures, and only that.
    let gone: Vec<Zone> = Zone::WHEEL.into_iter().chain(Zone::QUICK_MENU).chain(Zone::CAMERA).filter(|z| z.needs_the_camera_s_frames()).collect();
    assert_eq!(&gone[..3], [Zone::WheelPictures, Zone::BloomPeople, Zone::BloomWorld]);
    assert_eq!(&gone[3..], Zone::CAMERA);
}

/// Batch 1216 [11] (Enzo's picture: "BETA" and a cut green "D" over the N4N0 mark, left of Hide tiles): while a 3D picture was made
/// or a recording ran, the wing's name pill in a headset with no page up split into a 36-unit pill under the mark, and the progress
/// ("3D 45%") was drawn right-aligned inside it, under the mark and cut at the panel's edge. Now Hide tiles stays one pill with the mark,
/// whatever runs, and what runs is a chip right after BETA, in every language clear of Quit everything at the row's end.
#[test]
fn what_runs_is_said_after_the_beta_chip_and_never_cuts_the_wing_s_name() {
    use crate::overlay::orbit::zones::{Zone, QM_QUIT};
    let name = Zone::WingName.units().size();
    let headset = Zone::QmCaption.units().size() + vec2(0.0, BETA_ROW);
    let running = [
        Facts { vr_close: true, recording: true, recording_seconds: Some(3_723), capture_busy: true, ..facts() },
        Facts { vr_close: true, reconstructing: Some(1.0), ..facts() },
        Facts { vr_close: true, reconstructing: Some(0.45), ..facts() },
    ];
    for facts in &running {
        let pill = items(Zone::WingName, name, facts);
        assert_eq!(pill.len(), 1, "{pill:?}");
        assert_eq!(pill[0].rect, Rect::from_min_size(Pos2::ZERO, name), "Hide tiles is the whole pill while something runs");
        assert_eq!(pill[0].look, Look::HideWord);
    }
    for language in orbiters_i18n::Language::ALL {
        orbiters_i18n::in_language(language, || {
            for facts in running.iter().chain([&Facts { vr_close: true, ..facts() }]) {
                let (w, h) = (headset.x as u32, headset.y as u32);
                let mut canvas = crate::overlay::Canvas::new(w, h);
                let pixels = canvas.paint(0.0, |p| paint(p, Zone::QmCaption, headset, facts, None, None)).to_vec();
                let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
                let row = (h - BETA_ROW as u32)..h;
                let right = (0..w).rev().find(|x| row.clone().any(|y| alpha(*x, y) > 40)).expect("the beta chip shows");
                let said = format!("{language:?}, recording {}, 3D {:?}", facts.recording, facts.reconstructing);
                assert!((right as f32) < w as f32 - QM_QUIT - 4.0, "{said}: the row's chips reach x {right}, onto Quit everything");
                let chips = (0..w).filter(|x| row.clone().any(|y| alpha(*x, y) > 40)).collect::<Vec<_>>();
                let gaps = chips.windows(2).filter(|p| p[1] > p[0] + 2).count();
                let busy = facts.recording || facts.reconstructing.is_some();
                assert_eq!(gaps, usize::from(busy), "{said}: BETA alone, or BETA then what runs");
            }
        });
    }
}

/// Batch 1217 (Enzo's picture, the Quick Menu on the right hand: "the stop all button is slipping with the beta elements"): on the right
/// hand the wing and its caption are mirrored to the menu's left, Quit everything to the caption's left end, but the beta's row still
/// started at that end, under it. Laid as a headset lays the wing on each hand, painted in every language at rest, recording, and with a
/// 3D picture under way: Quit everything is inside the caption's beta row, and no chip's pixel comes within 3 px of it.
#[test]
#[cfg(windows)]
fn quit_everything_stays_clear_of_the_beta_row_on_either_hand() {
    use crate::overlay::orbit::zones::Zone;
    let headset = Zone::QmCaption.units().size() + vec2(0.0, BETA_ROW);
    let (w, h) = (headset.x as u32, headset.y as u32);
    for hand in [0, 1] {
        let places = crate::overlay::orbit::vr::quick_menu_places(hand);
        let at = |zone: Zone| places.iter().find(|p| p.zone == zone).unwrap().rect;
        let (caption, quit) = (at(Zone::QmCaption), at(Zone::QmQuit));
        // Quit everything in the caption's own pixels, as the caption is painted.
        let k = w as f32 / caption.width();
        let (left, right) = ((quit.left() - caption.left()) * k, (quit.right() - caption.left()) * k);
        let middle = (quit.center().y - caption.top()) * k;
        assert!(left >= 0.0 && right <= w as f32, "hand {hand}: Quit everything {left}..{right} is off the caption's row (0..{w})");
        assert!(middle > (h as f32 - BETA_ROW) && middle < h as f32, "hand {hand}: Quit everything's middle {middle} is not in the beta's row");
        let outer = if hand == 1 { left < w as f32 / 2.0 } else { right > w as f32 / 2.0 };
        assert!(outer, "hand {hand}: Quit everything is not at the wing's outer end");
        let base = Facts { vr_close: true, wing_on_the_left: quit.center().x < 0.0, ..facts() };
        assert!(quit_shown(&base));
        let unit = places.iter().find(|p| p.zone == Zone::QmQuit).unwrap().unit;
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                // Whatever runs of the three (batch 1308: only that is listed), and whatever is chosen of it.
                for runs in 1..8 {
                    let of = |mask: i32| crate::parts::quit_all::Selection { vrchat: mask & 1 != 0, steamvr: mask & 2 != 0, virtual_desktop: mask & 4 != 0 };
                    for mask in 0..8 {
                        let mut armed = base.clone();
                        armed.corner.armed = Some(Action::QuitAll);
                        armed.corner.running = of(runs);
                        armed.corner.quit_selection = of(mask);
                        let grown = quit_expand::grown(quit, unit, armed.corner.running);
                        let items = quit_expand::items(grown.width() / unit, grown.height() / unit, &armed);
                        assert_eq!(items.len(), 2 + runs.count_ones() as usize);
                        assert_eq!(items[0].action, if mask & runs == 0 { Action::Idle } else { Action::QuitAll });
                        assert_eq!(items[1].action, Action::QuitCancel);
                        let original = quit.translate(-grown.min.to_vec2());
                        let spot = Rect::from_min_max((original.min.to_vec2() / unit).to_pos2(), (original.max.to_vec2() / unit).to_pos2());
                        assert!(items[0].rect.contains_rect(spot.expand(5.0)));
                        for other in &items[1..] {
                            assert!(!other.rect.intersects(spot.expand(10.0)));
                            assert!(!other.rect.intersects(items[0].rect));
                        }
                        let card = Rect::from_min_size(pos2(0.0, 0.0), vec2(grown.width() / unit, grown.height() / unit));
                        for (a_i, a) in items.iter().enumerate() {
                            assert!(card.contains_rect(a.rect), "item {a_i} outside card: {:?} not in {:?}", a.rect, card);
                            for b in &items[a_i + 1..] {
                                assert!(!a.rect.intersects(b.rect), "items overlap: {:?} and {:?}", a.rect, b.rect);
                            }
                        }
                    }
                }
            });
        }
        let states = [
            base.clone(),
            Facts { recording: true, recording_seconds: Some(3_723), capture_busy: true, ..base.clone() },
            Facts { recording: true, recording_seconds: Some(u32::MAX), capture_busy: true, ..base.clone() },
            Facts { reconstructing: Some(0.45), ..base.clone() },
            Facts { reconstructing: Some(1.0), ..base.clone() },
        ];
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for facts in &states {
                    let mut canvas = crate::overlay::Canvas::new(w, h);
                    let pixels = canvas.paint(0.0, |p| paint(p, Zone::QmCaption, headset, facts, None, None)).to_vec();
                    let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
                    let row = (h - BETA_ROW as u32)..h;
                    let chips: Vec<u32> = (0..w).filter(|x| row.clone().any(|y| alpha(*x, y) > 40)).collect();
                    let said = format!("hand {hand}, {language:?}, recording {}, 3D {:?}", facts.recording, facts.reconstructing);
                    assert!(!chips.is_empty(), "{said}: the beta chip shows");
                    let near = chips.iter().find(|x| (**x as f32) > left - 3.0 && (**x as f32) < right + 3.0);
                    assert!(near.is_none(), "{said}: a chip reaches x {near:?}, onto Quit everything at {left}..{right}");
                    // The chips start at the row's free end: right after Quit everything on the right hand, at the caption's edge on the left.
                    let first = chips[0] as f32;
                    let start = if hand == 1 { right } else { 0.0 };
                    assert!(first - start < 12.0, "{said}: the beta chip starts at {first}, away from {start}");
                    let gaps = chips.windows(2).filter(|p| p[1] > p[0] + 2).count();
                    let busy = facts.recording || facts.reconstructing.is_some();
                    assert_eq!(gaps, usize::from(busy), "{said}: BETA alone, or BETA then what runs");
                }
                // When Quit everything is expanded, QmCaption draws nothing so no overlapping tooltip or BETA chip fights the card.
                let mut armed = base.clone();
                armed.corner.armed = Some(Action::QuitAll);
                armed.corner.running = crate::parts::quit_all::Selection::all(true);
                armed.corner.quit_selection = crate::parts::quit_all::Selection::all(true);
                armed.pointed = Some(Action::QuitAll);
                let mut canvas = crate::overlay::Canvas::new(w, h);
                let pixels = canvas.paint(0.0, |p| paint(p, Zone::QmCaption, headset, &armed, None, None)).to_vec();
                assert!(pixels.chunks_exact(4).all(|px| px[3] == 0), "hand {hand}, {language:?}: QmCaption stays clear while Quit everything is expanded");
            });
        }
    }
}

/// Request16 2 (Enzo's picture: "The upper part of this frame is cutout"): the wing's caption on a screen, with the name's row over "Your tools" and its
/// three-line hint, lost its top: the card is laid from the panel's foot as high as its words take, and the panel was lower than that. Painted as the overlay
/// paints it, in every language, on a screen (the name's row) and in a headset (the beta's row under it), with what it says at the Quick Menu's first openings
/// and with the longest words it can hold: the panel's top row is clear (the card's rounded top and its padding are inside), and the card's first row is
/// rounded (its corners clear), so nothing of it is cut.
#[test]
fn the_wings_caption_shows_whole_in_every_language() {
    use crate::overlay::orbit::zones::Zone;
    let screen = Zone::QmCaption.units().size();
    // In a headset the zone carries the beta's row at its foot too (`vr::quick_menu_places`).
    let headset = screen + vec2(0.0, BETA_ROW);
    let hints: [(&'static str, &'static str); 5] = [
        ("Your tools", "Worlds in 3D, videos, instances and 3D pictures."),
        // A Mac's, whose Quick Menu says the key that frees the mouse.
        ("Hold Left Option, then click a tool", "Worlds in 3D, videos, instances and pictures."),
        ("Left Option to click", ""),
        // The longest a caption can be: two lines of what it is, three of what it says, cut with an ellipsis.
        (
            "Worlds in 3D, videos, instances and 3D pictures, all in one place",
            "Worlds in 3D, videos, instances and 3D pictures. Worlds in 3D, videos, instances and 3D pictures. Worlds in 3D, videos, instances and 3D pictures.",
        ),
        ("Your tools", ""),
    ];
    for language in orbiters_i18n::Language::ALL {
        orbiters_i18n::in_language(language, || {
            for (desktop, size) in [(true, screen), (false, headset)] {
                for hint in hints {
                    let facts = Facts { desktop, n4n0: true, hint: Some(hint), ..Default::default() };
                    let (w, h) = (size.x as u32, size.y as u32);
                    let mut canvas = crate::overlay::Canvas::new(w, h);
                    let pixels = canvas.paint(0.0, |p| paint(p, Zone::QmCaption, size, &facts, None, None)).to_vec();
                    let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
                    let said = format!("{language:?}, desktop {desktop}, {:?}", hint.0);
                    assert!((0..w).all(|x| alpha(x, 0) == 0), "{said}: the card reaches the panel's top, cut there");
                    let top = (0..h).find(|y| (0..w).any(|x| alpha(x, *y) > 200)).expect("the card shows");
                    // Its first row is the card's rounded top: clear at both ends, solid in its middle.
                    assert!(alpha(1, top) < 128 && alpha(w - 2, top) < 128, "{said}: the card's top at row {top} is not rounded (cut)");
                    assert!(alpha(w / 2, top + 1) > 200, "{said}: the card's top edge");
                }
            }
        });
    }
}

/// VR1115 flaky: this test and the tab row's failed in one release run in three, as a retro test on another thread had made the whole process
/// retro while they measured (its monospace ran the caption's pill past its window, the tabs into the head's buttons). A test's look is its own.
#[test]
fn a_look_chosen_on_another_thread_leaves_this_ones() {
    let (said, heard) = std::sync::mpsc::channel();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let retro = std::thread::spawn(move || {
        set_style(&OrbitSettings { theme: MenuLook::Retro, accent: [200, 10, 10], ..Default::default() });
        said.send(look::retro()).unwrap();
        let _ = held.recv();
    });
    assert!(heard.recv().unwrap(), "retro over there");
    assert!(!look::retro() && look::accent() == egui::Color32::from_rgb(0x00, 0xda, 0x6d) && look::picture_look().is_none(), "the modern look here");
    assert!(captured_finish_style().is_none());
    release.send(()).unwrap();
    retro.join().unwrap();
}

/// Round 17's judges: "雨の摩天 / 楼". A long name breaks between words only.
#[test]
fn a_long_name_breaks_between_words() {
    let fits = |t: &str| t.chars().count() <= 15;
    assert_eq!(name_lines("Sky Dream", fits), ("Sky Dream".to_string(), None));
    assert_eq!(name_lines("Rainy Skyline - 雨の摩天楼", fits), ("Rainy Skyline -".to_string(), Some("雨の摩天楼".to_string())));
}

/// Round 15's pre-check: a song cut at two lines ends at a word, never in the middle of one.
#[test]
fn a_long_song_ends_at_a_word() {
    let fits = |t: &str| t.chars().count() <= 30;
    let cut = words_that_fit("IL SE VANTE D'AVOIR PARTICIPÉ AUX DESTRUCTIONS", fits).unwrap();
    assert_eq!(cut, "IL SE VANTE D'AVOIR PARTICIPÉ\u{2026}");
    assert!(words_that_fit("Supercalifragilisticexpialidocious-and-more-words-joined", |t| t.len() < 10).is_none());
}

use super::*;
use crate::overlay::orbit::zones::{self, Around};

fn facts() -> Facts {
    Facts {
        recent: (0..4).map(|i| Recent { dir: PathBuf::from(format!("s{i}")), title: format!("World {i}"), state: "3D picture, 2 h ago".into(), progress: None, picture: None, ..Default::default() }).collect(),
        timer: 3,
        n4n0: true,
        ..Default::default()
    }
}

#[test]
fn everything_lies_inside_its_part() {
    for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (960.0, 540.0), (1000.0, 900.0), (1700.0, 600.0)] {
        for around in [Around::Wheel, Around::QuickMenu] {
            for placed in zones::layout(around, vec2(w, h)) {
                let size = placed.logical();
                for item in items(placed.zone, size, &facts()) {
                    assert!(Rect::from_min_size(pos2(0.0, 0.0), size).expand(0.5).contains_rect(item.rect), "{w}x{h} {:?}: {:?} in {size:?}", placed.zone, item.rect);
                }
            }
        }
    }
}

#[test]
fn what_a_cell_says_stays_inside_its_shape() {
    for zone in Zone::WHEEL {
        let Some(ring) = zone.ring() else { continue };
        let anchor = ring.anchor();
        let (s, c) = ring.middle().to_radians().sin_cos();
        let across = vec2(c, s) * (ring.room() / 2.0);
        assert!(ring.contains(anchor), "{zone:?}");
        assert!(ring.contains(anchor + across * 0.98) && ring.contains(anchor - across * 0.98), "{zone:?}: {}", ring.room());
    }
}

/// What the first level offers around each menu.
fn first_level(list: &[Zone]) -> Vec<Action> {
    list.iter().filter(|z| z.group().is_none()).flat_map(|z| items(*z, z.units().size(), &facts())).map(|i| i.action).collect()
}

#[test]
fn world_search_instances_youtube_and_what_plays_come_first_on_both_menus_and_capture_is_one_among_them() {
    for list in [&Zone::WHEEL[..], &Zone::QUICK_MENU[..]] {
        let actions = first_level(list);
        for needed in [Action::Worlds, Action::Page(Target::Instances), Action::Page(Target::YouTube), Action::PlayPause, Action::Pictures, Action::All] {
            assert!(actions.contains(&needed), "{needed:?}");
        }
        // Taking a picture is inside 3D pictures, not beside the others.
        assert!(!actions.contains(&Action::Picture(PhotoMode::People)) && !actions.contains(&Action::Picture(PhotoMode::World)));
    }
    // And the two choices are a hover away on the wheel, whose second ring holds them.
    let bloom: Vec<Action> = zones::Group::Pictures.cells().iter().flat_map(|z| items(*z, z.units().size(), &facts())).map(|i| i.action).collect();
    assert!(bloom.contains(&Action::Picture(PhotoMode::People)) && bloom.contains(&Action::Picture(PhotoMode::World)) && !bloom.contains(&Action::Record), "a recording starts beside the camera alone");
}

/// Enzo, 2026-12-02 (his picture of All tools, crossed out): Ask N4N0, Call, VRChat cache, FPS booster and Open Orbiters leave All tools,
/// on the desktop and in a headset, whatever can work here. Where each stays: Ask is the head's tab on every other page and N4N0's
/// conversation in Social; Call is in N4N0's own menu; VRChat's cache is Home's card (SteamVR's dashboard is Home); the FPS booster is in
/// Settings here (`settings_sheet`); Orbiters' window is the tray's. Social is a live tile there, two columns wide.
#[test]
fn all_tools_has_none_of_what_enzo_crossed_out() {
    for desktop in [true, false] {
        for soon in [true, false] {
            let f = Facts { desktop, calls_soon: soon, can_call: !soon, can_states: true, can_light: true, sheet: Some(Sheet::All), ..facts() };
            let laid = sheet_items(Sheet::All, &f);
            let actions: Vec<Action> = laid.iter().map(|i| i.action).collect();
            for gone in [Action::Talk, Action::Page(Target::Call), Action::Booster, Action::AssistantSwitch, Action::CameraVideo] {
                assert!(!actions.contains(&gone), "desktop {desktop}: {gone:?}");
            }
            assert!(!laid.iter().any(|i| matches!(i.look, Look::Small { label: "VRChat cache" | "Ask N4N0" | "Call" | "FPS booster" | "Open Orbiters" | "Video", .. })));
            // Beside them, REQUEST15 item 2 stays as merged: Translation on the desktop too, no QR code tile.
            assert_eq!(actions.contains(&Action::Translate), orbiters_core::here::HERE.reads(), "desktop {desktop}");
            assert!(!actions.contains(&Action::Page(Target::Qr)), "desktop {desktop}");
            let social = laid.iter().find(|i| i.look == Look::SocialLive).expect("Social's live tile");
            let small = laid.iter().find(|i| matches!(i.look, Look::Small { .. })).expect("an accessory");
            assert!(social.rect.width() > small.rect.width() * 1.8 && social.rect.height() > small.rect.height() * 1.8, "two columns by two rows: {:?} {:?}", social.rect, small.rect);
        }
    }
    // The FPS booster's page is still one press from a sheet in a headset: Settings', where SteamVR is.
    let settings: Vec<Action> = sheet_items(Sheet::Settings, &Facts { desktop: false, sheet: Some(Sheet::Settings), ..facts() }).into_iter().map(|i| i.action).collect();
    assert_eq!(settings.contains(&Action::Booster), orbiters_core::here::HERE.steam_vr);
}

#[test]
fn all_tools_offers_only_what_can_work_here() {
    let names = |f: &Facts| -> Vec<&'static str> {
        sheet_items(Sheet::All, f)
            .iter()
            .filter_map(|i| match i.look {
                Look::Hero { label, .. } | Look::Small { label, .. } => Some(label),
                Look::NowPlaying => Some("Now playing"),
                _ => None,
            })
            .collect()
    };
    let desktop = Facts { desktop: true, sheet: Some(Sheet::All), ..facts() };
    let on = names(&desktop);
    // The tabs would only repeat the large tiles: Enzo, and nowhere else.
    assert!(!items(Zone::SheetBack, vec2(704.0, 445.5), &desktop).iter().any(|i| matches!(i.look, Look::HeadTab { .. })));
    for absent in ["Call", "Avatar state", "Light", "Fast walk", "VR settings"] {
        assert!(!on.contains(&absent), "{absent} on a desktop with none of it");
    }
    for present in ["Worlds in 3D", "YouTube", "Instances", "Now playing", "Media", "Settings"] {
        assert!(on.contains(&present), "{present}");
    }
    let vr = names(&Facts { desktop: false, can_call: true, can_states: true, can_light: true, ..facts() });
    for present in ["Avatar state", "Light", "Fast walk", "VR settings"] {
        assert!(vr.contains(&present), "{present}");
    }
    // They all fit the page, without overlapping (but the assistant's switch, on Ask N4N0's corner).
    for list in [sheet_items(Sheet::All, &Facts { can_call: true, can_states: true, can_light: true, ..facts() }), sheet_items(Sheet::Pictures, &facts())] {
        let list = apart_from_assistant_switch(list);
        for (i, a) in list.iter().enumerate() {
            // The gallery runs past the page's foot, clipped, and scrolls.
            let scrolls = matches!(a.look, Look::Capture(_));
            assert!(a.rect.left() >= 0.0 && a.rect.right() <= 1024.0 && a.rect.top() >= 0.0 && (scrolls || a.rect.bottom() <= 576.0), "{:?}", a.rect);
            for b in &list[i + 1..] {
                // Share lies on its own picture's tile (batch 1332).
                let its_share = matches!((a.look, b.look), (Look::Capture(n), Look::TileAct(m, TileAct::Share)) if n == m) && a.rect.contains_rect(b.rect);
                assert!(its_share || !a.rect.intersects(b.rect), "{:?} {:?}", a.look, b.look);
            }
        }
    }
}

/// `items` without the assistant's switch and the band round it, once it is checked that they lie on Ask N4N0's tile alone, the switch
/// last and so the one a press there takes.
fn apart_from_assistant_switch(items: Vec<Item>) -> Vec<Item> {
    let corner = |i: &Item| i.action == Action::AssistantSwitch || (i.action == Action::Idle && matches!(i.look, Look::Blank));
    for (n, part) in items.iter().enumerate().filter(|(_, i)| corner(i)) {
        let tile = items.iter().find(|t| t.action == Action::Talk && t.rect.contains_rect(part.rect)).unwrap_or_else(|| panic!("{:?} off Ask N4N0's tile", part.rect));
        for other in items.iter().filter(|o| !corner(o) && o.rect != tile.rect) {
            assert!(!other.rect.intersects(part.rect), "{:?} on the switch's corner", other.action);
        }
        if part.action == Action::AssistantSwitch {
            assert_eq!(hit(&items, part.rect.center()), Some(n), "the switch takes a press on it");
        }
    }
    items.into_iter().filter(|i| !corner(i)).collect()
}

/// Ask N4N0's switch (Enzo, 2026-11-16): on its tile's corner on the wing, the strip and All tools, wherever N4N0 is on; a press on it
/// switches, a press just off it does nothing, and the rest of the tile still opens Ask N4N0. Never so small a laser or a finger misses it.
#[test]
fn ask_n4n0_has_the_assistant_switch_on_its_corner() {
    let on = facts();
    // The wing's and the strip's Ask N4N0 are the desktop's: a headset has Fast walk there ([`a_headset_s_wing_has_fast_walk_where_ask_was`]).
    let desk = Facts { desktop: true, ..on.clone() };
    let lists = [
        ("wing", items(Zone::WingTalk, vec2(78.0, 80.0), &desk)),
        ("strip", strip(600.0, 52.0, &desk)),
    ];
    for (name, list) in lists {
        let tile = list.iter().find(|i| i.action == Action::Talk).unwrap_or_else(|| panic!("{name}: no Ask N4N0")).rect;
        let switches: Vec<&Item> = list.iter().filter(|i| i.action == Action::AssistantSwitch).collect();
        assert_eq!(switches.len(), 1, "{name}");
        let switch = switches[0].rect;
        assert!(tile.contains_rect(switch) && switch.right() == tile.right() && switch.top() == tile.top(), "{name}: {switch:?} on {tile:?}'s top right corner or end");
        assert!(switch.width() >= 30.0 && switch.height() >= 18.0, "{name}: {switch:?} large enough to hit");
        assert!(switch.area() <= tile.area() * 0.32, "{name}: the tile stays mostly the page's");
        let at = |p: Pos2| hit(&list, p).map(|i| list[i].action);
        assert_eq!(at(switch.center()), Some(Action::AssistantSwitch), "{name}");
        // Just off the switch, on the tile's side: nothing.
        assert_eq!(at(switch.left_center() - vec2(2.0, 0.0)), Some(Action::Idle), "{name}: left of it");
        if switch.bottom() < tile.bottom() {
            assert_eq!(at(switch.center_bottom() + vec2(0.0, 2.0)), Some(Action::Idle), "{name}: under it");
        }
        // The tile's own middle and its other corners open Ask N4N0 (on a wide tile the right end is all the switch's).
        let mut rest = vec![tile.left_bottom() + vec2(3.0, -3.0), tile.left_top() + vec2(3.0, 3.0), pos2(tile.left() + (switch.left() - tile.left()) / 2.0, tile.center().y)];
        if switch.bottom() < tile.bottom() {
            rest.push(tile.right_bottom() - vec2(3.0, 3.0));
        }
        for p in rest {
            assert_eq!(at(p), Some(Action::Talk), "{name}: {p:?}");
        }
        apart_from_assistant_switch(list);
    }
    // N4N0 off: no assistant to switch.
    for list in [items(Zone::WingTalk, vec2(78.0, 80.0), &Facts { n4n0: false, ..desk.clone() }), sheet_items(Sheet::All, &Facts { n4n0: false, ..on.clone() })] {
        assert!(list.iter().all(|i| i.action != Action::AssistantSwitch));
    }
    // Off, the tile says so, and its caption says how to have it back; the page's button turns it on.
    let off = Facts { assistant_off: true, talk: TalkNow::AssistantOff, ..on.clone() };
    assert_eq!(tile_line(Action::Talk, &off).as_deref(), Some(tr("Assistant off: nothing listens")));
    assert_eq!(caption(Action::AssistantSwitch, &off).map(|c| c.0), Some(tr("Assistant off").to_string()));
    assert_eq!(caption(Action::AssistantSwitch, &on).map(|c| c.0), Some(tr("Assistant on").to_string()));
    assert_eq!(caption(Action::TalkToggle, &off).map(|c| c.0), Some(tr("Turn the assistant on").to_string()));
}

/// Enzo, 2026-12-01: a YouTube video in Chrome showed no link on Now playing. Once the link is known, the wing's Now playing has it
/// on a chip of its own at its right end that copies it, the rest of the tile still playing and pausing; nothing without a link.
#[test]
fn the_wing_s_now_playing_has_its_youtube_link() {
    let size = vec2(162.0, 61.5);
    let song = Facts { music: Some(("A video".into(), true)), ..facts() };
    let none = items(Zone::WingPlaying, size, &song);
    assert!(none.iter().all(|i| !matches!(i.action, Action::PlayingLink(_))), "no link yet: {none:?}");
    let linked = Facts { can_copy_playing: true, ..song.clone() };
    let list = items(Zone::WingPlaying, size, &linked);
    let chip = list.iter().find(|i| i.action == Action::PlayingLink(Target::CopyPlaying)).expect("the link's chip").rect;
    assert!(chip.width() >= 26.0, "a laser's size: {chip:?}");
    assert!(list[0].rect.contains_rect(chip), "on the tile");
    assert_eq!(hit(&list, chip.center()).map(|i| list[i].action), Some(Action::PlayingLink(Target::CopyPlaying)));
    assert_eq!(hit(&list, list[0].rect.left_center() + vec2(10.0, 0.0)).map(|i| list[i].action), Some(Action::PlayPause));
    // Nothing playing: no chip, whatever the menu says.
    assert!(items(Zone::WingPlaying, size, &Facts { music: None, ..linked }).iter().all(|i| !matches!(i.action, Action::PlayingLink(_))));
}

/// Enzo, 2026-12-01: "On the quick menu overlay, replace the 'Assistant' tile by a 'fast walk' tile." In a headset the wing's and
/// the strip's fifth tile is Fast walk, lit while it is on, its caption saying what it does; Ask N4N0 stays one press away on the
/// head's tabs and in All tools. On the desktop, where Fast walk cannot work, the tile is still Ask N4N0.
#[test]
fn a_headset_s_wing_has_fast_walk_where_ask_was() {
    let vr = Facts { desktop: false, ..facts() };
    let wing = items(Zone::WingTalk, vec2(78.0, 80.0), &vr);
    assert!(wing.iter().any(|i| i.action == Action::FastWalk), "{wing:?}");
    assert!(wing.iter().all(|i| !matches!(i.action, Action::Talk | Action::AssistantSwitch)), "{wing:?}");
    let row = strip(600.0, 52.0, &vr);
    assert!(row.iter().any(|i| i.action == Action::FastWalk) && row.iter().all(|i| i.action != Action::Talk), "{row:?}");
    let tile = wing.iter().find(|i| i.action == Action::FastWalk).unwrap();
    assert!(!is_selected(tile, &vr), "off: not lit");
    assert!(is_selected(tile, &Facts { fast_walk: true, ..vr.clone() }), "on: lit");
    assert!(caption(Action::FastWalk, &vr).is_some_and(|c| c.1.contains("Walk faster")));
    // The head's tabs carry Socials (B1210: Ask replaced by Socials, with N4N0 pinned at top of Socials), and the Quick Menu's Social wing keeps the Ask microphone.
    assert!(items(Zone::SheetBack, Zone::SheetBack.units().size(), &Facts { sheet: Some(Sheet::Pictures), ..vr.clone() }).iter().any(|i| i.action == Action::Social));
    assert!(items(Zone::WingSocial, Zone::WingSocial.units().size(), &vr).iter().any(|i| i.action == Action::Talk));
    // The desktop keeps Ask N4N0 there.
    let desk = Facts { desktop: true, ..facts() };
    assert!(items(Zone::WingTalk, vec2(78.0, 80.0), &desk).iter().any(|i| i.action == Action::Talk));
    assert!(strip(600.0, 52.0, &desk).iter().all(|i| i.action != Action::FastWalk));
}

/// Batch 1315: a person had to restart SteamVR to be back where they stand. While Fast walk is off and left them away, its tiles have the way back,
/// and a press on the rest of the tile is still the switch.
#[test]
fn fast_walk_s_tile_has_the_way_back_while_it_left_the_person_away() {
    let back = space_sheet::pick(SpacePick::Ask(crate::vr_space::Ask::WalkBack));
    let vr = Facts { desktop: false, walk_left: Some(12), ..facts() };
    for list in [items(Zone::WingTalk, vec2(78.0, 80.0), &vr), strip(600.0, 52.0, &vr)] {
        let chip = list.iter().find(|i| i.action == back).unwrap_or_else(|| panic!("{list:?}")).rect;
        let tile = list.iter().find(|i| i.action == Action::FastWalk).unwrap().rect;
        assert!(tile.contains_rect(chip) && chip.width() >= 30.0, "{chip:?} in {tile:?}");
        let size = (tile.height() * 0.42).clamp(18.0, 32.0);
        let x = layout::tile_icon_x(tile, size, Action::FastWalk, &vr);
        assert!(x + size / 2.0 <= chip.left() + 2.0 && x - size / 2.0 >= tile.left(), "the figure is beside the button: {x} in {tile:?}");
        assert_eq!(hit(&list, chip.center()).map(|i| list[i].action), Some(back));
        assert_eq!(hit(&list, pos2(tile.left() + 8.0, tile.bottom() - 8.0)).map(|i| list[i].action), Some(Action::FastWalk));
    }
    assert!(caption(back, &vr).is_some_and(|c| c.1.contains("12 m")));
    for none in [Facts { walk_left: None, ..vr.clone() }, Facts { fast_walk: true, ..vr.clone() }] {
        assert!(items(Zone::WingTalk, vec2(78.0, 80.0), &none).iter().all(|i| i.action != back));
    }
}

/// Enzo: a retro look, of one colour or with its pictures in theirs.
#[test]
fn the_retro_ramp_goes_through_the_one_colour_and_keeps_what_is_transparent() {
    let ramp = retro_ramp([0x20, 0xe0, 0x60]);
    assert_eq!(ramp.len(), 256);
    assert!(ramp[0][1] < 30 && ramp[140][1] >= 0xd0 && ramp[255][0] > 0x90, "dark, the colour, nearly white");
    let mut pixels = vec![128, 128, 128, 255, 0, 0, 0, 0, 128, 128, 128, 128];
    in_ramp(&mut pixels, 3, [0, 0, 3, 1], &ramp);
    assert_eq!(&pixels[4..8], &[0, 0, 0, 0], "transparent stays");
    assert!(pixels[1] > pixels[0], "tinted");
    assert_eq!(pixels[11], 128, "its alpha stays");
    assert!(pixels[9] <= 128 && pixels[8] <= 128, "still premultiplied");
}

/// What the sheet of settings sends is what the app's settings take, or a press would do nothing, silently.
#[test]
fn what_the_sheet_of_settings_saves_is_taken_by_the_settings() {
    use orbiters_core::settings::{AudioEndpoint, Settings};
    let patch = serde_json::json!({ "orbit": { "layout": OrbitLayout::Strip, "vr_motion": VrMotion::Matched, "theme": MenuLook::Retro, "accent": [1, 2, 3], "retro_color": [4, 5, 6], "retro_pictures": true } });
    let (saved, left_out) = Settings::default().patched(&patch);
    assert!(left_out.is_empty(), "{left_out:?}");
    let o = saved.orbit;
    assert_eq!((o.layout, o.vr_motion, o.theme, o.accent, o.retro_color, o.retro_pictures), (OrbitLayout::Strip, VrMotion::Matched, MenuLook::Retro, [1, 2, 3], [4, 5, 6], true));
    let device = AudioEndpoint { id: "a".into(), name: "Speakers".into() };
    let (saved, left_out) = saved.patched(&serde_json::json!({ "vr_audio": { "output": Some(&device) } }));
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(saved.vr_audio.output.as_ref(), Some(&device));
    let none: Option<&AudioEndpoint> = None;
    let (saved, left_out) = saved.patched(&serde_json::json!({ "vr_audio": { "output": none } }));
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(saved.vr_audio.output, None, "leave it as it is");
    // Settings saved before these fields keep what they had, with the defaults for the new.
    let old: orbiters_core::settings::OrbitSettings = serde_json::from_str("{}").unwrap();
    assert_eq!((old.layout, old.theme, old.accent), (OrbitLayout::Wing, MenuLook::Modern, [0x00, 0xda, 0x6d]));
}

/// Enzo, 2026-11-13: "the page tabs at the top doesn't look the same depending on which page we are on (e.g. youtube vs settings), unify them". In each of the five
/// languages, on a screen and in a headset: every page that has tabs has the same six at the same places, each its icon and its whole name, one lit; whatever plays,
/// whatever is pointed at, beside the wing or not. While a capture shows or a recording runs they are icons, again the same on every page, clear of what the head
/// holds then.
#[test]
fn one_tab_row_on_every_page() {
    use orbiters_i18n::{in_language, Language};
    let pages: Vec<(Sheet, &str)> = vec![
        (Sheet::Worlds, "Worlds"), (Sheet::Results, "YouTube"), (Sheet::Menu, "YouTube"), (Sheet::Instances, "Instances"), (Sheet::Pictures, "Media"),
        (Sheet::Social, "Socials"), (Sheet::Settings, "Settings"), (Sheet::Tracking, "VR settings"), (Sheet::Mics, "Microphones"), (Sheet::Booster, "Boost FPS"), (Sheet::Closing, "Closing effect"),
        (Sheet::Menu, "Avatar state"), (Sheet::Menu, "QR code"), (Sheet::VideoHistory, "Video history"), (Sheet::AvatarGun, "Avatar gun"),
    ];
    let size = Zone::SheetBack.units().size();
    for language in Language::ALL {
        in_language(language, || {
            for desktop in [false, true] {
                let row = |facts: &Facts| -> Vec<(Action, Rect, bool, bool, u32)> {
                    items(Zone::SheetBack, size, facts).into_iter().filter_map(|i| match i.look {
                        Look::HeadTab { on, named, size, .. } => Some((i.action, i.rect, on, named, size.to_bits())),
                        _ => None,
                    }).collect()
                };
                let same = |a: &[(Action, Rect, bool, bool, u32)], b: &[(Action, Rect, bool, bool, u32)]| a.iter().zip(b).all(|(x, y)| (x.0, x.1, x.3, x.4) == (y.0, y.1, y.3, y.4)) && a.len() == b.len();
                for condensed in [false, true] {
                    let mut first: Option<Vec<(Action, Rect, bool, bool, u32)>> = None;
                    for (sheet, title) in &pages {
                        for (music, pointed, beside_wing) in [(None, None, false), (Some(("A rather long song name - its artist".to_string(), true)), Some(Action::Pictures), true)] {
                            let mut facts = Facts { desktop, sheet: Some(*sheet), sheet_title: (*title).into(), music, pointed, beside_wing, ..facts() };
                            if condensed {
                                facts.view_showing = true;
                                facts.recording = true;
                            }
                            let tabs = row(&facts);
                            let what = format!("{language:?} desktop {desktop} condensed {condensed} {sheet:?} {title}");
                            assert_eq!(tabs.len(), 6, "{what}");
                            assert_eq!(tabs.iter().filter(|t| t.2).count(), 1, "{what}: one tab lit");
                            assert!(tabs.iter().all(|t| t.3 != condensed), "{what}: named {}", !condensed);
                            match &first {
                                None => first = Some(tabs.clone()),
                                Some(first) => assert!(same(first, &tabs), "{what}: the same row as on the first page
{first:?}
{tabs:?}"),
                            }
                            let head = head(&facts, size.x);
                            let others: Vec<Rect> = [Some(head.close), Some(head.peek), head.hide_view, head.small_view, head.stop].into_iter().flatten().collect();
                            for t in &tabs {
                                assert!(t.1.left() > head.back.right() && others.iter().all(|o| !o.intersects(t.1)), "{what}: {t:?} clear of the head's buttons {others:?}");
                            }
                            if !condensed {
                                // Every name whole at its size, the least of which is still a laser's read.
                                assert!(f32::from_bits(tabs[0].4) >= TAB_FONT_LEAST, "{what}");
                                for (action, rect, on, _, bits) in &tabs {
                                    let label = HEAD_TOOLS.iter().find(|t| t.0 == *action).map(|t| tr_ctx("tile", t.2)).unwrap();
                                    assert!(measure(label, &head_tab_font(f32::from_bits(*bits), *on)) <= rect.width() - TAB_LEAD - 4.0 + 0.5, "{what}: {label} whole in {rect:?}");
                                }
                            }
                        }
                    }
                }
            }
        });
    }
    // Free space opens from its widget on All tools, where somebody put it: no tab in the head row is lit.
    let free_space = Facts { sheet: Some(Sheet::FreeSpace), sheet_title: free_space_sheet::TITLE.into(), ..facts() };
    assert!(HEAD_TOOLS.iter().all(|t| !tab_lit(&free_space, t.0)), "no tab lit while Free space is open");
    // A page reached from All tools lights All tools, and its tab there goes to All tools rather than closing the page; the tool's own tab closes its page.
    let settings = Facts { sheet: Some(Sheet::Settings), sheet_title: "Settings".into(), ..facts() };
    assert!(tab_lit(&settings, Action::All) && !tool_is_open(&settings, Action::All));
    let youtube = Facts { sheet: Some(Sheet::Menu), sheet_title: "YouTube".into(), ..facts() };
    assert!(tab_lit(&youtube, Action::Page(Target::YouTube)) && !tab_lit(&youtube, Action::All));
    // The fifth tab is Socials (Action::Social), lit for both friends and N4N0 conversations inside Social.
    assert_eq!(HEAD_TOOLS[4], (Action::Social, icons::USERS, "Socials"));
    let friend = Facts {
        sheet: Some(Sheet::Social),
        sheet_title: social_sheet::TITLE.into(),
        social: SocialFacts { open: SocialKey::Person(share_sheet::person_key("usr_00000000-0000-4000-8000-000000000001")), ..SocialFacts::default() },
        ..facts()
    };
    assert!(tab_lit(&friend, Action::Social) && !tab_lit(&friend, Action::All));
    let n4n0 = Facts {
        sheet: Some(Sheet::Social),
        sheet_title: social_sheet::TITLE.into(),
        social: SocialFacts { open: SocialKey::N4n0, ..SocialFacts::default() },
        ..facts()
    };
    assert!(tab_lit(&n4n0, Action::Social) && tool_is_open(&n4n0, Action::Talk));
}

/// Under the menu, in a headset, as on the wing: a way to put the tiles away. Not where the sheet has its own close, nor on a screen.
#[test]
fn the_strip_can_be_hidden_in_a_headset() {
    let hide = |facts: &Facts| strip(600.0, 52.0, facts).into_iter().filter(|i| i.action == Action::Hide).collect::<Vec<_>>();
    let vr = Facts { vr_close: true, sheet: None, ..facts() };
    let found = hide(&vr);
    assert_eq!(found.len(), 1);
    let all = apart_from_assistant_switch(strip(600.0, 52.0, &vr));
    for (i, a) in all.iter().enumerate() {
        assert!(a.rect.right() <= 600.0 && a.rect.width() >= 50.0, "{:?}", a.rect);
        for b in &all[i + 1..] {
            assert!(!a.rect.intersects(b.rect), "{:?} {:?}", a.rect, b.rect);
        }
    }
    assert!(hide(&Facts { vr_close: false, sheet: None, ..facts() }).is_empty());
    assert!(hide(&Facts { vr_close: true, sheet: Some(Sheet::Pictures), ..facts() }).is_empty());
}

/// Dragging along the bar goes through the colours and stops at its ends, wherever the pointer goes.
#[test]
fn a_drag_along_the_colour_bar_follows_it_and_stays_on_it() {
    let bar = hue_bar();
    assert_eq!(hue_at(bar.left() - 200.0), hue_at(bar.left()));
    assert_eq!(hue_at(bar.right() + 200.0), hue_at(bar.right()));
    let along: Vec<[u8; 3]> = (0..=8).map(|n| hue_at(bar.left() + bar.width() * n as f32 / 8.0)).collect();
    for pair in along.windows(2) {
        assert_ne!(pair[0], pair[1], "every step of it is another colour");
    }
}

#[test]
fn the_sheet_of_settings_offers_what_was_asked_and_fits() {
    let modern = Facts { sheet: Some(Sheet::Settings), ..facts() };
    let retro = Facts { orbit: OrbitSettings { theme: MenuLook::Retro, ..Default::default() }, ..modern.clone() };
    let picks = |f: &Facts| sheet_items(Sheet::Settings, f).iter().filter_map(|i| if let Action::Set(p) = i.action { Some(p) } else { None }).collect::<Vec<_>>();
    for pick in [Pick::Layout(OrbitLayout::Strip), Pick::Motion(VrMotion::Springy), Pick::Motion(VrMotion::Matched), Pick::Theme(MenuLook::Retro), Pick::Swatch(0), Pick::Hue, Pick::Sound(true)] {
        assert!(picks(&modern).contains(&pick), "{pick:?}");
    }
    assert!(!picks(&modern).contains(&Pick::Pictures(true)), "of the retro look alone");
    assert!(picks(&retro).contains(&Pick::Pictures(true)));
    for list in [sheet_items(Sheet::Settings, &modern), sheet_items(Sheet::Settings, &retro)] {
        for (i, a) in list.iter().enumerate() {
            assert!(a.rect.right() <= 1024.0 && a.rect.bottom() <= 576.0, "{:?}", a.rect);
            assert!(list[i + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{:?}", a.look);
        }
    }
    assert!(sheet_items(Sheet::All, &facts()).iter().any(|i| i.action == Action::Settings), "from All tools");
}

#[test]
fn a_title_reads_without_what_its_page_separates_its_parts_with() {
    assert_eq!(clean_title("Laurent Colson - Memories Of The Future \\\\ Wave \\\\"), "Laurent Colson - Memories Of The Future \u{b7} Wave");
    assert_eq!(clean_title("A | B"), "A \u{b7} B");
    assert_eq!(clean_title("Plain"), "Plain");
}

#[test]
fn all_tools_shows_what_matters_most_largest() {
    let area = |facts: &Facts, name: &str| {
        sheet_items(Sheet::All, facts)
            .iter()
            .find(|i| matches!(i.look, Look::Hero { label, .. } | Look::Small { label, .. } if label == name))
            .map(|i| i.rect.area())
            .unwrap_or_else(|| panic!("{name}"))
    };
    let facts = Facts { desktop: true, ..facts() };
    assert!(area(&facts, "Worlds in 3D") > area(&facts, "YouTube"), "the first thing of all");
    for main in ["YouTube", "Instances", "Media"] {
        // No QR code among them since REQUEST15 (a tile beside VRChat's camera alone).
        for accessory in ["Settings", "Suggest", "World feedback", "Translation"].into_iter().filter(|a| *a != "Translation" || orbiters_core::here::HERE.reads()) {
            assert!(area(&facts, main) > area(&facts, accessory) * 1.1, "{main} against {accessory}");
        }
    }
    // What plays has its controls where it is, and no page to go to.
    let items = sheet_items(Sheet::All, &Facts { music: Some(("A song".into(), true)), volume: Some((50, false)), ..facts.clone() });
    for action in [Action::PlayPause, Action::Previous, Action::Next, Action::Volume(true), Action::Volume(false), Action::Mute] {
        assert!(items.iter().any(|i| i.action == action), "{action:?}");
    }
    assert!(!items.iter().any(|i| i.action == Action::Page(Target::Music)));
    // Its timeline takes the pointer only when the app playing it lets it: a press then says where.
    let playing = Facts { music: Some(("A song".into(), true)), music_times: Some((30, 120)), ..facts.clone() };
    assert!(sheet_items(Sheet::All, &playing).iter().any(|i| matches!(i.look, Look::Timeline) && i.action == Action::Idle));
    assert_eq!(timeline_fraction(&Facts { can_seek: true, ..playing.clone() }, 0.0), Some(0.0));
    let movable = Facts { can_seek: true, ..playing };
    let rect = sheet_items(Sheet::All, &movable).into_iter().find(|i| matches!(i.look, Look::Timeline)).unwrap();
    assert_eq!(rect.action, Action::Timeline);
    assert!((timeline_fraction(&movable, timeline_bar(rect.rect).center().x).unwrap() - 0.5).abs() < 0.001);
    assert_eq!(timeline_fraction(&Facts { music_times: None, ..movable.clone() }, 300.0), None);

    // Enzo, 2026-11-16: the volume is the playing app's alone, and says so; an app without sound has no volume buttons (nothing to set, not the computer's
    // in its place), its place kept clear of the timeline.
    let app = Facts { volume: Some((50, false)), music_app: "Chrome".into(), ..movable.clone() };
    assert!(caption(Action::Volume(true), &app).unwrap().1.contains("Chrome"));
    assert!(caption(Action::Mute, &app).unwrap().1.contains("Chrome"));
    assert_eq!(caption(Action::Volume(true), &Facts { music_app: String::new(), ..app.clone() }).unwrap().1, tr("Your computer's volume."), "where apps have none of their own");
    let unfound = Facts { volume: None, volume_unfound: true, ..movable.clone() };
    let items = sheet_items(Sheet::All, &unfound);
    assert!(!items.iter().any(|i| matches!(i.action, Action::Volume(_) | Action::Mute)));
    let timeline = |facts: &Facts| sheet_items(Sheet::All, facts).into_iter().find(|i| matches!(i.look, Look::Timeline)).unwrap().rect;
    assert_eq!(timeline(&unfound), timeline(&app), "the volume's place kept");
    // Its level is grabbed and dragged as the timeline is (Enzo, 2026-11-16): between its minus and its plus, on none of the card's other controls, its
    // ends 0 and 100 where its thumb is drawn there; none where there is no volume.
    let items = sheet_items(Sheet::All, &app);
    let grab = items.iter().find(|i| i.action == Action::VolumeBar).expect("its level takes the pointer").rect;
    for other in items.iter().filter(|i| matches!(i.action, Action::Volume(_) | Action::Mute | Action::Timeline | Action::PlayingLink(_))) {
        assert!(!other.rect.intersects(grab.shrink(0.5)), "{:?} on the level", other.action);
    }
    assert!(grab.height() >= 36.0 && grab.width() >= 70.0, "large enough for a laser: {grab:?}");
    let bar = volume_bar_in(grab);
    assert_eq!((volume_at(&app, bar.left()), volume_at(&app, bar.center().x), volume_at(&app, bar.right())), (Some(0), Some(50), Some(100)));
    assert_eq!((volume_at(&app, grab.left() - 40.0), volume_at(&app, grab.right() + 40.0)), (Some(0), Some(100)), "held past its ends");
    assert_eq!(volume_at(&unfound, 300.0), None);
    assert!(caption(Action::VolumeBar, &app).unwrap().1.contains("Chrome"));
}

/// Batch 1201 B (Enzo: "when hovering a 3D picture thumbnail, show buttons 'Around me', 'small view', 'Share to ..' and when it's showing,
/// 'Hide'. Also, when one is showing make it obvious which one it is by showing it selected"): in a headset, the tile a laser is on gets
/// its buttons over it, whole inside it and in view, each pressed before the tile under it; Hide only on the one showing, which is lit
/// as the one whatever its path's slashes. Share is there before that and stays where it is ([`every_tile_has_its_share_pointed_at_or_not`]).
#[test]
fn a_3d_picture_s_tile_gets_its_buttons_under_the_laser_and_the_one_showing_is_lit() {
    let base = Facts { sheet: Some(Sheet::Pictures), desktop: false, ..facts() };
    let tile_rect = |f: &Facts, n: usize| sheet_items(Sheet::Pictures, f).into_iter().find(|i| i.action == Action::Capture(n)).unwrap().rect;
    let acts_on = |f: &Facts, n: usize| sheet_items(Sheet::Pictures, f).into_iter().filter_map(|i| match i.action { Action::Tile(m, act) if m == n => Some((act, i.rect)), _ => None }).collect::<Vec<_>>();
    // Nothing pointed: Share alone.
    assert_eq!(acts_on(&base, 0).iter().map(|a| a.0).collect::<Vec<_>>(), [TileAct::Share]);
    // The laser on tile 1, found from where it is on the page.
    let tile = tile_rect(&base, 1);
    assert_eq!(gallery_tile_at(&base, tile.center()), Some(1));
    assert_eq!(gallery_tile_at(&base, pos2(tile.center().x, GALLERY_TOP - 4.0)), None, "the toolbar is not a tile");
    let pointed = Facts { gallery_pointed: Some(1), ..base.clone() };
    let acts = acts_on(&pointed, 1);
    assert_eq!(acts.iter().map(|a| a.0).collect::<Vec<_>>(), [TileAct::Share, TileAct::Around, TileAct::Small]);
    assert_eq!(acts[0].1, acts_on(&base, 1)[0].1, "Share stays where it was");
    let items = sheet_items(Sheet::Pictures, &pointed);
    for (act, rect) in &acts {
        assert!(tile.contains_rect(*rect) && rect.top() >= GALLERY_TOP, "{act:?} {rect:?} in {tile:?}");
        assert!(rect.height() >= 44.0, "a laser's size");
        assert_eq!(hit(&items, rect.center()).map(|i| items[i].action), Some(Action::Tile(1, *act)), "the button, not the tile under it");
        assert!(caption(Action::Tile(1, *act), &pointed).is_some_and(|c| c.0.contains("World 1")));
    }
    // Its words stay clear of the buttons.
    assert!(acts.iter().skip(1).all(|(_, r)| r.bottom() <= acts[0].1.top()));
    // Showing (its folder written the other way): lit, and Hide on it.
    assert!(!tile_showing(&pointed, 1));
    let showing = Facts { view_dir: Some(PathBuf::from("s1")), view_small: true, view_showing: true, ..pointed.clone() };
    assert!(tile_showing(&showing, 1) && !tile_showing(&showing, 0));
    assert_eq!(acts_on(&showing, 1).last().map(|a| a.0), Some(TileAct::Hide));
    let deep = Facts { recent: [Recent { dir: PathBuf::from("C:/Sessions/s1"), ..Default::default() }].into_iter().collect(), gallery_pointed: Some(0), view_dir: Some(PathBuf::from("C:\\Sessions\\s1")), ..base.clone() };
    assert!(tile_showing(&deep, 0), "the same folder with the other slashes");
    // On a screen Share alone (a capture turns on the sheet there).
    assert_eq!(acts_on(&Facts { desktop: true, ..pointed.clone() }, 1), [acts[0]]);
    let one_of = |kind| Facts { recent: [Recent { dir: PathBuf::from("x"), kind, ..Default::default() }].into_iter().collect(), gallery_pointed: Some(0), ..base.clone() };
    for desktop in [false, true] {
        let on = |kind| acts_on(&Facts { desktop, ..one_of(kind) }, 0).into_iter().map(|a| a.0).collect::<Vec<_>>();
        assert_eq!(on(RecentKind::Picture), [TileAct::Share]);
        assert!(on(RecentKind::Video).is_empty());
        let said = |kind| caption(Action::Tile(0, TileAct::Share), &Facts { desktop, ..one_of(kind) }).unwrap().1;
        assert!(said(RecentKind::Picture) != said(RecentKind::Capture) && said(RecentKind::NoView).contains("once its 3D is made"));
    }
    // A recording with no 3D yet: what makes it, now or once they leave VR, and what stops it once it is asked for (batch 1235).
    let recording = one_of(RecentKind::NoView);
    let make = |f: &Facts| acts_on(f, 0).into_iter().map(|a| a.0).collect::<Vec<_>>();
    assert_eq!(make(&recording), [TileAct::Share, TileAct::Make(Make::Now), TileAct::Make(Make::AfterVr)]);
    assert_eq!(make(&Facts { recent_making: vec![(0, Some(0.42))], ..recording.clone() }), [TileAct::Share, TileAct::Make(Make::Now), TileAct::Make(Make::AfterVr), TileAct::Make(Make::Stop)]);
    assert_eq!(make(&Facts { desktop: true, ..recording.clone() }), [TileAct::Share], "on a screen the window makes it");
    let costs = |make| caption(Action::Tile(0, TileAct::Make(make)), &recording).unwrap().1;
    assert!(costs(Make::Now).contains("graphics card") && costs(Make::AfterVr).contains("costs your game nothing"));
    // Scrolled so that the tile's top is under the toolbar: only the buttons whole in view.
    let scrolled = Facts { gallery_scroll: tile.top() - GALLERY_TOP + 30.0, ..pointed.clone() };
    assert!(acts_on(&scrolled, 1).iter().all(|(_, r)| r.top() >= GALLERY_TOP));
    // A low tile: one row of round buttons, still inside it.
    let low = Rect::from_min_size(pos2(0.0, 100.0), vec2(300.0, 110.0));
    let rects = tile_act_rects(low, 4);
    assert!(rects.iter().all(|r| low.contains_rect(*r) && r.width() == r.height()));
}

/// Owner, batch 1332: the gallery's pictures HAVE their Share, on every tile that can go to friends and not only on the one pointed at, in a headset and on a
/// screen. At least 2 cm each way there (a unit of the page is 0.66 mm at VRChat's menu's own size), its word whole in every language or its sign alone, clear of
/// the tile's words and of its other buttons, in one place whatever is pointed at, scrolling with its tile.
#[test]
fn every_tile_has_its_share_pointed_at_or_not() {
    let kinds = [RecentKind::Capture, RecentKind::NoView, RecentKind::Picture, RecentKind::Video, RecentKind::Picture, RecentKind::Capture, RecentKind::NoView];
    let base = Facts { sheet: Some(Sheet::Pictures), recent: kinds.iter().enumerate().map(|(i, kind)| Recent { dir: PathBuf::from(format!("s{i}")), title: format!("World {i}"), kind: *kind, ..Default::default() }).collect(), ..facts() };
    let shares = |f: &Facts| sheet_items(Sheet::Pictures, f).into_iter().filter_map(|i| if let Action::Tile(n, TileAct::Share) = i.action { Some((n, i.rect)) } else { None }).collect::<Vec<_>>();
    const UNIT_MM: f32 = 704.0 / 1024.0 * 0.962;
    let mut with_word = 0;
    for desktop in [false, true] {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let f = Facts { desktop, ..base.clone() };
                let at_rest = shares(&f);
                // The seventh tile's is under the page's foot.
                assert_eq!(at_rest.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2, 4, 5], "{language:?}");
                for &(n, share) in &at_rest {
                    let tile = tiles_on_page(&f).find(|t| t.0 == n).unwrap().1;
                    assert!(tile.contains_rect(share) && share.width().min(share.height()) * UNIT_MM >= 20.0, "{language:?}: {share:?} in {tile:?}");
                    let word = measure(tr("Share"), &look::font(15.0, weight::BOLD));
                    assert!((share.width() - share.height()).abs() < 1.0 || share.width() >= word + 26.0 + 20.0, "{language:?}: the word is {word}, its button {}", share.width());
                    assert!(share.left() - tile.left() >= tile.width() / 2.0, "{language:?}: room for the world's name");
                    let items = sheet_items(Sheet::Pictures, &f);
                    assert_eq!(hit(&items, share.center()).map(|i| items[i].action), Some(Action::Tile(n, TileAct::Share)));
                    with_word += usize::from(share.width() > share.height() + 1.0);
                    // Pointed at, with everything that can come on it: Share where it was, and nothing on it.
                    let pointed = Facts { gallery_pointed: Some(n), view_dir: Some(PathBuf::from(format!("s{n}"))), make_away: Some((9, "Studio PC".into())), recent_making: vec![(n, Some(0.4))], ..f.clone() };
                    assert_eq!(shares(&pointed), at_rest, "{language:?}");
                    for item in sheet_items(Sheet::Pictures, &pointed) {
                        let other = matches!(item.action, Action::Tile(_, act) if act != TileAct::Share);
                        assert!(!other || (tile.contains_rect(item.rect) && !item.rect.intersects(share)), "{language:?}: {:?} on Share", item.action);
                    }
                }
            });
        }
    }
    assert!(with_word > 0, "the word itself where it is short");
    // Half under the page's foot or under the toolbar, the part in view is pressed: it comes and goes with its tile.
    let tile = gallery_rects(&base).0[6];
    let foot = Facts { gallery_scroll: GALLERY_TOP + tile.bottom() - 10.0 - 22.0 - 576.0, ..base.clone() };
    assert!(shares(&foot).iter().any(|(n, r)| *n == 6 && (r.height() - 22.0).abs() < 0.5 && r.bottom() == 576.0), "{:?}", shares(&foot));
    let top = Facts { gallery_scroll: gallery_rects(&base).0[0].bottom() - 10.0 - 22.0, ..base.clone() };
    assert!(shares(&top).iter().any(|(n, r)| *n == 0 && (r.height() - 22.0).abs() < 0.5 && r.top() == GALLERY_TOP), "{:?}", shares(&top));
    // A drag that starts on it scrolls, as on its tile; while one is picked to be sent from Social, a press picks it.
    assert!(scrolls_with_a_drag(Sheet::Pictures, &Look::TileAct(0, TileAct::Share)));
    assert!(shares(&Facts { social_picking: true, ..base }).is_empty());
}

#[test]
fn the_gallery_scrolls_through_everything_and_keeps_its_buttons_on_top() {
    let many = |n: usize| Facts { recent: (0..n).map(|i| Recent { dir: PathBuf::from(format!("s{i}")), title: format!("W{i}"), state: String::new(), progress: None, picture: None, ..Default::default() }).collect(), desktop: true, ..facts() };
    let captures = |f: &Facts| sheet_items(Sheet::Pictures, f).iter().filter_map(|i| if let Look::Capture(n) = i.look { Some(n) } else { None }).collect::<Vec<_>>();
    let start = many(200);
    let shown = captures(&start);
    assert!(shown.contains(&0) && shown.len() < 30, "only what shows is laid on the page: {}", shown.len());
    let max = max_scroll(Sheet::Pictures, &start);
    assert!(max > 1000.0);
    let end = Facts { gallery_scroll: max, ..start.clone() };
    assert!(captures(&end).contains(&199), "the last one can be reached");
    assert!(!captures(&end).contains(&0));
    // A few captures do not scroll at all.
    assert_eq!(max_scroll(Sheet::Pictures, &many(2)), 0.0);
    // A capture passing under the buttons never takes their press.
    let middle = Facts { gallery_scroll: 90.0, ..start };
    let items = sheet_items(Sheet::Pictures, &middle);
    let button = items.iter().find(|i| i.action == Action::Picture(PhotoMode::People)).unwrap().rect;
    let on = hit(&items, button.center()).unwrap();
    assert_eq!(items[on].action, Action::Picture(PhotoMode::People));
}

/// Round 3's judges, of the headset: "11-12 px tiles, thin scroll handles, tight chips". Every target on a sheet is at least 2 degrees across its
/// short side, at the arm's length a sheet is used at: page pixels are 0.62 mm there, with 0.9 mm a unit of the menu.
#[test]
fn what_can_be_pressed_on_a_sheet_is_large_enough_for_a_laser() {
    const MM_A_PIXEL: f32 = 0.0009 * 0.6875 * 1000.0;
    const AT_MM: f32 = 550.0;
    let degrees = |pixels: f32| 2.0 * (pixels * MM_A_PIXEL / 2.0 / AT_MM).atan().to_degrees();
    let tile = |n: usize| (0..n).map(|i| Recent { title: format!("W{i}"), kind: RecentKind::Picture, ..Default::default() }).collect::<Gallery>();
    let vr = Facts { desktop: false, can_call: true, can_states: true, can_light: true, music: Some(("A song".into(), true)), music_times: Some((30, 120)), can_seek: true, volume: Some((50, false)), recent: tile(60), ..Facts::default() };
    let visits = vec![WorldVisit { here: false, name: "A world".into(), earlier: vec![("a".into(), "Sat 06:33".into()); 3], ..Default::default() }; 20];
    let videos = vec![VideoTile { id: String::new(), title: "A".into(), channel: "B".into(), duration: None, picture: None }; 12];
    let sheets = [
        (Sheet::All, vr.clone()),
        (Sheet::Pictures, vr.clone()),
        (Sheet::Instances, Facts { worlds_visited: visits, ..vr.clone() }),
        (Sheet::Results, Facts { videos, ..vr.clone() }),
        (Sheet::Social, vr.clone()),
    ];
    for (sheet, facts) in sheets {
        let mut smallest = (f32::MAX, String::new());
        for item in sheet_items(sheet, &Facts { sheet: Some(sheet), ..facts.clone() }) {
            if item.action == Action::Idle {
                continue;
            }
            // At today's page size, the default (batch 1202 round 3: the page's targets scale with it, the rest do not). The person may
            // choose smaller, down to 60 % (Enzo, batch 1205): that is checked below.
            let side = item.rect.width().min(item.rect.height());
            if side < smallest.0 {
                smallest = (side, format!("{:?}", item.look));
            }
        }
        println!("{sheet:?}: smallest target {} px = {:.1} degrees ({})", smallest.0, degrees(smallest.0), smallest.1);
        assert!(degrees(smallest.0) >= 2.0, "{sheet:?}: {} {} px", smallest.1, smallest.0);
        // At the smallest size the person can choose (60 %), still over a degree: small, but a steady laser's.
        let least = smallest.0 * orbiters_core::settings::OrbitSettings::PAGE_SIZES_VR[0];
        assert!(degrees(least) >= 1.2 * 0.99, "{sheet:?} at 60 %: {} {least} px = {:.2} degrees", smallest.1, degrees(least));
    }
}

/// Round 3's judges: "the first row cut mid-picture at rest".
#[test]
fn a_list_comes_to_rest_with_its_first_row_whole() {
    let visits = vec![WorldVisit::default(); 40];
    let facts = Facts { worlds_visited: visits, sheet: Some(Sheet::Instances), ..Facts::default() };
    assert_eq!(snap_scroll(Sheet::Instances, &facts, 0.0), 0.0);
    let row = VISIT_HEIGHT + VISIT_GAP;
    assert_eq!(snap_scroll(Sheet::Instances, &facts, row * 3.0 + 20.0), row * 3.0);
    assert_eq!(snap_scroll(Sheet::Instances, &facts, row * 3.0 + 80.0), row * 4.0);
    let max = max_scroll(Sheet::Instances, &facts);
    assert_eq!(snap_scroll(Sheet::Instances, &facts, max), max, "its very end stays its end");
}

/// Enzo: "when I click on a capture, instead of showing me the capture in 3D, it teleports me in a weird page".
/// Batch 1218: a video of Media plays on the sheet as a player: its picture pressed plays and pauses, one row of play, where it is and its
/// sound, none on another, all on the page; no photo or 3D control; the head's Back its one way back; a file that cannot play has no control.
#[test]
fn a_video_plays_on_the_sheet_with_its_own_row() {
    let recent: Gallery = [Recent { title: "After The Rain".into(), kind: RecentKind::Video, ..Default::default() }, Recent { title: "A world".into(), kind: RecentKind::Picture, ..Default::default() }].into_iter().collect();
    let clip = Clip { playing: true, sound: true, position: 13.0, duration: 229.0, volume: 0.6, size: [640, 360], ..Default::default() };
    let facts = Facts { recent, sheet: Some(Sheet::Pictures), opened: Some(0), clip: Some(clip.clone()), ..Facts::default() };
    let items = sheet_items(Sheet::Pictures, &facts);
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
    for action in [Action::ClipSeek, Action::ClipVolume] {
        assert_eq!(items.iter().filter(|i| i.action == action).count(), 1, "{action:?}: one bar, the one a drag finds");
    }
    assert_eq!(items.iter().filter(|i| i.action == Action::ClipToggle).count(), 2, "the picture and its button");
    assert!(!items.iter().any(|i| matches!(i.action, Action::PictureStep(_) | Action::SeeInApp | Action::FullView | Action::PictureBack)), "no photo or 3D control");
    assert!(super::items(Zone::SheetBack, Zone::SheetBack.units().size(), &facts).iter().any(|i| i.action == Action::Back));
    let row: Vec<_> = items.iter().filter(|i| !matches!(i.look, Look::ClipView)).collect();
    let stage = items.iter().find(|i| matches!(i.look, Look::ClipView)).unwrap().rect;
    for (k, a) in row.iter().enumerate() {
        assert!(page.contains_rect(a.rect) && !a.rect.intersects(stage), "{:?} on the page, under the picture", a.look);
        assert!(a.rect.height() >= 44.0, "{:?} large enough for a laser", a.look);
        for b in &row[k + 1..] {
            assert!(!a.rect.intersects(b.rect), "{:?} on {:?}", a.look, b.look);
        }
        assert!(caption(a.action, &facts).is_some(), "{:?} says what it does", a.action);
    }
    // The time after the bar and the speaker before the volume lie between them.
    let seek = items.iter().find(|i| i.action == Action::ClipSeek).unwrap().rect;
    let volume = items.iter().find(|i| i.action == Action::ClipVolume).unwrap().rect;
    assert!(seek.right() + CLIP_TIME_W + 12.0 <= volume.left() - 38.0);
    // No sound in the file: no volume. Not playable: nothing to press, the picture and why.
    let silent = Facts { clip: Some(Clip { sound: false, ..clip.clone() }), ..facts.clone() };
    assert!(!sheet_items(Sheet::Pictures, &silent).iter().any(|i| i.action == Action::ClipVolume));
    let failed = Facts { clip: Some(Clip { failed: true, ..Default::default() }), ..facts.clone() };
    assert!(sheet_items(Sheet::Pictures, &failed).iter().all(|i| i.action == Action::Idle));
    // Its words: Pause while it plays, Play again at its end; its tile says it plays here, not in a window.
    assert_eq!(clip_play_words(&facts), tr_ctx("media", "Pause"));
    assert_eq!(clip_play_words(&Facts { clip: Some(Clip { ended: true, ..clip.clone() }), ..facts.clone() }), tr_ctx("media", "Play again"));
    let gallery = Facts { opened: None, clip: None, ..facts.clone() };
    assert!(!caption(Action::Capture(0), &gallery).unwrap().1.contains("window"));
    // A picture opened, with no video playing, is the picture as before.
    let picture = Facts { opened: Some(1), clip: None, ..facts };
    assert!(sheet_items(Sheet::Pictures, &picture).iter().any(|i| matches!(i.look, Look::BigPicture(1))));
}

#[test]
fn a_tile_acts_for_itself_and_a_picture_shows_large_with_a_way_back() {
    let kinds = [RecentKind::Capture, RecentKind::Picture, RecentKind::NoView, RecentKind::Picture];
    let recent: Gallery = kinds.iter().map(|kind| Recent { title: "A world".into(), kind: *kind, ..Default::default() }).collect();
    let facts = Facts { recent, sheet: Some(Sheet::Pictures), ..Facts::default() };
    let items = sheet_items(Sheet::Pictures, &facts);
    for n in 0..kinds.len() {
        assert!(items.iter().any(|i| i.action == Action::Capture(n) && matches!(i.look, Look::Capture(m) if m == n)), "{n}");
        assert!(caption(Action::Capture(n), &facts).is_some(), "says what it does");
    }
    assert!(!items.iter().any(|i| matches!(i.action, Action::Page(_))), "no page of captures to share");
    // What it shows can be chosen, on the page itself.
    assert!(items.iter().any(|i| i.action == Action::Filter(GalleryFilter::Captures)));
    assert!(caption(Action::Filter(GalleryFilter::Captures), &facts).is_some());
    // Large: its way back is the sheet's own Back, one place (round 11's judges found two), the list keeps its place, and the steps go from picture to picture.
    let opened = Facts { opened: Some(1), gallery_scroll: 40.0, ..facts.clone() };
    let large = sheet_items(Sheet::Pictures, &opened);
    assert!(!large.iter().any(|i| i.action == Action::PictureBack), "no second way back on the page");
    assert!(super::items(Zone::SheetBack, Zone::SheetBack.units().size(), &opened).iter().any(|i| i.action == Action::Back));
    assert!(!large.iter().any(|i| matches!(i.action, Action::Capture(_) | Action::Filter(_) | Action::ScrollBar)));
    assert_eq!(picture_beside(&opened, 1, true), Some(3));
    assert_eq!(picture_beside(&opened, 1, false), None);
    assert!(!large.iter().any(|i| i.action == Action::PictureStep(false)), "nothing before it");
    assert!(large.iter().any(|i| i.action == Action::PictureStep(true)));
    assert_eq!(picture_beside(&opened, 3, true), None);
    assert_eq!(max_scroll(Sheet::Pictures, &opened), 0.0);
    // The same list is the same list, however large: nothing compares its tiles each frame.
    let again = facts.recent.clone();
    assert!(again == facts.recent);
    assert!(facts.recent != kinds.iter().map(|_| Recent::default()).collect::<Gallery>());
}

/// Enzo, in the headset: "when I grab a tile to scroll down, it just opens it".
#[test]
fn what_lies_in_a_list_waits_to_see_whether_it_is_a_drag_and_what_is_fixed_does_not() {
    let list = Look::Capture(0);
    assert!(scrolls_with_a_drag(Sheet::Pictures, &list));
    assert!(scrolls_with_a_drag(Sheet::Instances, &Look::Chip { group: 0, visit: 0 }));
    assert!(!scrolls_with_a_drag(Sheet::Pictures, &Look::Picture(PhotoMode::World)), "its buttons on top act at once");
    assert!(!scrolls_with_a_drag(Sheet::Pictures, &Look::Record));
}

#[test]
fn previous_instances_scroll_through_every_world_and_lay_only_what_shows() {
    let visit = |i: usize| WorldVisit { here: false, world_id: format!("wrld_{i}"), name: format!("W{i}"), line: String::new(), location: format!("wrld_{i}:1"), earlier: Vec::new(), picture: None, star: Default::default() };
    let facts = Facts { worlds_visited: (0..100).map(visit).collect(), desktop: true, ..facts() };
    let rows = |f: &Facts| sheet_items(Sheet::Instances, f).iter().filter_map(|i| if let Look::Visit(n) = i.look { Some(n) } else { None }).collect::<Vec<_>>();
    assert!(rows(&facts).len() <= 8);
    let max = max_scroll(Sheet::Instances, &facts);
    assert!(rows(&Facts { gallery_scroll: max, ..facts.clone() }).contains(&99), "the last can be reached");
    for scroll in [0.0, 500.0, max] {
        let shown = rows(&Facts { gallery_scroll: scroll, ..facts.clone() });
        let range = visits_shown(scroll);
        assert!(shown.iter().all(|n| range.contains(n)), "{scroll}: {shown:?} {range:?}");
    }
}

#[test]
fn youtube_results_are_one_list_and_lay_only_what_shows() {
    let video = |i: usize| VideoTile { id: String::new(), title: format!("V{i}"), channel: "C".into(), duration: None, picture: None };
    let facts = Facts { videos: (0..200).map(video).collect(), desktop: true, ..facts() };
    let tiles = |f: &Facts| sheet_items(Sheet::Results, f).iter().filter_map(|i| if let Look::Video(n) = i.look { Some(n) } else { None }).collect::<Vec<_>>();
    assert!(tiles(&facts).contains(&0) && tiles(&facts).len() < 16);
    let max = max_scroll(Sheet::Results, &facts);
    assert!(tiles(&Facts { gallery_scroll: max, ..facts.clone() }).contains(&199), "the last can be reached");
    assert!(scrolls_with_a_drag(Sheet::Results, &Look::Video(0)));
    assert!(scrolls_with_a_drag(Sheet::Results, &Look::VideoCopy(0)));
    assert!(!scrolls_with_a_drag(Sheet::Results, &Look::Back), "its back acts at once");
    // Its Drop lies on top of its tile, for the pointer too.
    let items = sheet_items(Sheet::Results, &facts);
    let chip = items.iter().find(|i| i.action == Action::VideoDrop(0)).unwrap().rect;
    assert_eq!(items[hit(&items, chip.center()).unwrap()].action, Action::VideoDrop(0));
    for scroll in [0.0, 900.0, max] {
        let shown = tiles(&Facts { gallery_scroll: scroll, ..facts.clone() });
        assert!(shown.iter().all(|n| videos_shown(scroll).contains(n)), "{scroll}: {shown:?}");
    }
}

/// Enzo: "there should be an easy button to speak to it where it's clear as day when it listens or not".
/// Batch 1129 I, round 2: the answers' cards on Ask N4N0's page, laser-sized buttons for what makes sense in VR (Go there,
/// Invite me, Profile, Wear), none for what is the window's alone (a picture, a project); in the one scroll of the
/// conversation, laid only where they show.
#[test]
fn the_talking_page_shows_the_answers_cards_with_their_vr_buttons() {
    use orbiters_n4n0::cited::Cited;
    let world = "wrld_0a1b2c3d-0000-4000-8000-000000000001";
    let refs = vec![
        Cited::World { id: world.into(), name: "Sunset Chill House".into(), author: None, people: None },
        Cited::Instance { location: format!("{world}:222~region(eu)"), world: "Sunset Chill House".into() },
        Cited::User { id: "usr_0a1b2c3d-0000-4000-8000-0000000000a1".into(), name: "Pebble".into() },
        Cited::Picture { path: "C:/Pictures/VRChat_1.png".into(), world: "Rooftop Bar".into(), taken: 1 },
    ];
    let base = Facts {
        sheet: Some(Sheet::Social),
        talk_lines: vec![(true, "good map".into()), (false, "Try Sunset Chill House.".into())],
        talk_refs: vec![Vec::new(), refs],
        talk_worlds: true,
        ..facts()
    };
    let cards = |f: &Facts| sheet_items(Sheet::Social, f).into_iter().filter(|i| matches!(i.action, Action::TalkCard(..))).collect::<Vec<_>>();
    let shown = cards(&base);
    assert_eq!(shown.iter().map(|i| i.action).collect::<Vec<_>>(), [Action::TalkCard(1, 0), Action::TalkCard(1, 1), Action::TalkCard(1, 2)], "no button for the picture");
    for i in &shown {
        assert!(i.rect.height() >= 48.0 && i.rect.width() >= 150.0, "laser-sized: {:?}", i.rect);
    }
    // Profile waits for a VRChat account on show; Go there for the 3D worlds sheet.
    let card = |f: &Facts, j: usize| talk_card_act(&f.talk_refs[1][j], f).unwrap().2;
    assert!(card(&base, 0) && card(&base, 1) && !card(&base, 2));
    let signed = Facts { talk_account: Some("usr_me".into()), talk_worlds: false, ..base.clone() };
    assert!(!card(&signed, 0) && card(&signed, 2));
    // The cards make the conversation longer: it scrolls, and what scrolled away has no button.
    let long = Facts { talk_lines: [base.talk_lines.clone(), (0..10).map(|i| (i % 2 == 0, "A sentence of a fair length said here. ".repeat(3))).collect()].concat(), ..base.clone() };
    assert!(social_sheet::talk_max(&long) > social_sheet::talk_max(&Facts { talk_refs: Vec::new(), ..long.clone() }));
    assert!(cards(&Facts { gallery_scroll: 2000.0, ..long }).is_empty());
    // The log shows no cards.
    assert!(cards(&Facts { talk_actions: true, ..base }).is_empty());
}

#[test]
fn the_talking_page_has_one_button_says_where_it_stands_and_scrolls_its_conversation() {
    let items = sheet_items(Sheet::Social, &facts());
    assert_eq!(items.iter().filter(|i| i.action == Action::TalkToggle).count(), 1);
    assert!(!items.iter().any(|i| i.action == Action::NewConversation), "nothing to start over yet");
    let listening = Facts { talk: TalkNow::Listening(0.5), ..facts() };
    assert_eq!(caption(Action::TalkToggle, &listening).unwrap().0, "Listening");
    assert_ne!(caption(Action::TalkToggle, &facts()).unwrap().0, "Listening");
    let talked = Facts { talk_lines: (0..40).map(|i| (i % 2 == 0, "A sentence of a fair length said here. ".repeat(3))).collect(), ..facts() };
    assert!(sheet_items(Sheet::Social, &talked).iter().any(|i| i.action == Action::NewConversation));
    assert!(social_sheet::talk_max(&talked) > 1000.0);
    assert_eq!(social_sheet::talk_max(&Facts { talk_lines: vec![(true, "Hello".into())], ..facts() }), 0.0);
}

/// Request23: Retry at the foot of the page for a failed turn, disabled while it waits, giving way to a question.
#[test]
fn the_ask_page_retries_a_failed_turn() {
    let failed = |can: bool| Facts { talk_retry: Some((9, if can { "Retry".into() } else { "Retry in 25 s".into() }, can)), talk_lines: vec![(true, "put me in orange".into())], ..facts() };
    let item = |f: &Facts| sheet_items(Sheet::Social, f).into_iter().find(|i| i.look == Look::RetryTurn);
    assert!(item(&facts()).is_none());
    let shown = item(&failed(true)).unwrap();
    assert_eq!(shown.action, Action::RetryTurn);
    assert!(shown.rect.bottom() <= 576.0 && shown.rect.right() <= 1024.0);
    assert!(talk_bottom(&failed(true)) < shown.rect.top(), "the conversation ends above it");
    assert_eq!(item(&failed(false)).unwrap().action, Action::Idle, "not a press before its moment");
    assert_eq!(caption(Action::RetryTurn, &failed(true)).unwrap().0, "Retry");
    // A question or what is being done comes first.
    assert!(item(&Facts { talk_question: Some("?".into()), ..failed(true) }).is_none());
    assert!(item(&Facts { talk_doing: Some("x".into()), ..failed(true) }).is_none());
}

/// REQUEST20 6: what N4N0 asks is answered with a press as well as by voice, and what it did is a press away.
#[test]
fn the_ask_page_answers_and_lists_what_n4n0_did() {
    let asked = Facts { talk_question: Some("N4N0 will do this if you say yes: Boop \"Sam\". Say yes to do it.".into()), talk_question_id: Some(1), ..facts() };
    let items = sheet_items(Sheet::Social, &asked);
    let rect = |a: Action| items.iter().find(|i| i.action == a).map(|i| i.rect).unwrap_or_else(|| panic!("{a:?}"));
    let (yes, no) = (rect(Action::AskAnswer(true)), rect(Action::AskAnswer(false)));
    assert!(!yes.intersects(no) && no.right() < yes.left(), "No, then Yes, apart");
    let talk = rect(Action::TalkToggle);
    assert!(!yes.intersects(talk) && !no.intersects(talk) && yes.bottom() <= 576.0, "on the conversation's side, on the page");
    assert!(talk_question_card(&asked).contains_rect(yes) && talk_question_card(&asked).contains_rect(no));
    // Verify4-r21 P6: what does not fit whole is not answered there; a bio does, in any of its letters.
    let unanswered = Facts { talk_question_id: None, ..asked.clone() };
    assert!(!sheet_items(Sheet::Social, &unanswered).iter().any(|i| matches!(i.action, Action::AskAnswer(_))));
    for bio in ["word ".repeat(102), "W".repeat(512), "字".repeat(512), "é".repeat(512)] {
        assert!(talk_question_fits(&format!("N4N0 will do this if you say yes: Set your VRChat bio to \"{bio}\". Say yes to do it.")), "{bio}");
    }
    assert!(!talk_question_fits(&"many words ".repeat(400)));
    // And all of it is painted inside its card.
    for question in ["W".repeat(512), "wide WORDS and narrow ones ".repeat(22), "字".repeat(512), "a-b ".repeat(128)] {
        let facts = Facts { sheet: Some(Sheet::Social), talk_question: Some(question.clone()), talk_question_id: Some(1), ..facts() };
        let card = talk_question_card(&facts);
        let (_, height) = talk_question_font(&question).unwrap();
        assert!(card.top() >= TALK_TOP - 0.5 && height <= TALK_QUESTION_ROOM, "{question}");
    }
    // A long question has room: its card grows, its buttons stay on the page.
    let long = Facts { talk_question: Some("N4N0 will do this if you say yes: Boop \"Sam\"; Set your VRChat status to Busy; Set your VRChat status text to \"brb, food\". Say yes to do them.".into()), ..facts() };
    assert!(talk_question_card(&long).height() > talk_question_card(&asked).height());
    assert!(sheet_items(Sheet::Social, &long).iter().all(|i| i.rect.top() >= 0.0 && i.rect.bottom() <= 576.0));
    assert!(caption(Action::AskAnswer(true), &asked).is_some() && caption(Action::AskAnswer(false), &asked).is_some());
    // Nothing asked: no buttons; nothing done: no Actions.
    assert!(!sheet_items(Sheet::Social, &facts()).iter().any(|i| matches!(i.action, Action::AskAnswer(_) | Action::TalkActions)));
    let logged = Facts { talk_log: (0..20).map(|i| TalkLogRow { said: format!("Action {i}"), ..Default::default() }).collect(), ..facts() };
    let chip = sheet_items(Sheet::Social, &logged).into_iter().find(|i| i.action == Action::TalkActions).expect("Actions").rect;
    assert!(chip.top() >= 0.0 && chip.right() <= 1024.0);
    // With a conversation too, Actions sits beside New conversation, never over it.
    let both = Facts { talk_lines: vec![(true, "Hi".into())], ..logged.clone() };
    let items = sheet_items(Sheet::Social, &both);
    let new = items.iter().find(|i| i.action == Action::NewConversation).unwrap().rect;
    let actions = items.iter().find(|i| i.action == Action::TalkActions).unwrap().rect;
    assert!(!new.intersects(actions));
    assert!(social_sheet::talk_max(&Facts { talk_actions: true, ..logged.clone() }) > 500.0, "the log scrolls");
    // The question leaves the conversation less room, never under it.
    let long = Facts { talk_lines: (0..40).map(|i| (i % 2 == 0, "A sentence of a fair length said here. ".repeat(3))).collect(), ..facts() };
    assert!(social_sheet::talk_max(&Facts { talk_question: asked.talk_question.clone(), ..long.clone() }) > social_sheet::talk_max(&long));
}

/// When N4N0 speaks it shows, wherever the person is in these menus.
/// In a headset, where the one thing to do about the lesser Fast walk is seen: on its own tile.
#[test]
fn fast_walk_s_tile_says_what_would_make_it_better() {
    let on = Facts { fast_walk: true, ..facts() };
    let said = |f: &Facts| caption(Action::FastWalk, f).unwrap().1;
    assert!(said(&on).contains("On: you walk faster"));
    let lesser = Facts { fast_walk_lesser: Some("Restart SteamVR once for the better Fast walk."), ..on.clone() };
    assert_eq!(said(&lesser), "Restart SteamVR once for the better Fast walk. Press to turn it off.");
    assert_eq!(tile_line(Action::FastWalk, &on).as_deref(), Some("On: press to turn it off"), "the tile itself says it is on and how to stop it");
    assert!(said(&Facts { fast_walk: false, ..lesser }).contains("Walk faster"), "off: nothing to do about it");
}

#[test]
fn what_n4n0_says_shows_in_the_caption_and_a_sheet_s_head() {
    let facts = Facts { n4n0_says: Some("It is sunny".into()), ..facts() };
    assert_eq!(said_now(&facts), Some(("N4N0".to_string(), "It is sunny".to_string())));
    assert_eq!(status_now(&facts).unwrap().1, "It is sunny");
    // What stopped a picture goes before it.
    let stopped = Facts { note: Some(("a".into(), "b".into())), ..facts };
    assert_eq!(said_now(&stopped).unwrap().0, "a");
}

/// Enzo: "be able to grab the scrolling bar too".
#[test]
fn a_list_that_scrolls_has_a_bar_to_grab_and_it_reaches_both_ends() {
    let facts = Facts { recent: (0..120).map(|i| Recent { dir: PathBuf::from(format!("s{i}")), title: String::new(), state: String::new(), progress: None, picture: None, ..Default::default() }).collect(), sheet: Some(Sheet::Pictures), desktop: true, ..facts() };
    let bar = sheet_items(Sheet::Pictures, &facts).into_iter().find(|i| i.action == Action::ScrollBar).expect("a bar");
    assert!(bar.rect.right() <= 1024.0 && bar.rect.left() >= 980.0, "mostly off the tiles");
    assert_eq!(scroll_from_bar(Sheet::Pictures, &facts, 0.0), 0.0);
    assert_eq!(scroll_from_bar(Sheet::Pictures, &facts, 576.0), max_scroll(Sheet::Pictures, &facts));
    // A few captures have none.
    let few = Facts { recent: facts.recent[..2].iter().cloned().collect(), ..facts.clone() };
    assert!(!sheet_items(Sheet::Pictures, &few).iter().any(|i| i.action == Action::ScrollBar));
}

/// Enzo: "I don't see a copy link button anymore".
#[test]
fn a_youtube_result_says_it_copies_its_link_and_shows_when_it_did() {
    let video = VideoTile { id: String::new(), title: "V".into(), channel: "C".into(), duration: None, picture: None };
    let facts = Facts { videos: vec![video], desktop: true, ..facts() };
    let items = sheet_items(Sheet::Results, &facts);
    let copy = items.iter().find(|i| matches!(i.look, Look::VideoCopy(0))).expect("a button");
    assert_eq!(copy.action, Action::Video(0));
    assert_eq!(items[hit(&items, copy.rect.center()).unwrap()].action, Action::Video(0));
    let drop = items.iter().find(|i| i.action == Action::VideoDrop(0)).unwrap();
    assert!(!copy.rect.intersects(drop.rect));
}

/// While a capture shows there is a way to hide it from any sheet.
#[test]
fn a_sheet_has_hide_3d_while_a_capture_shows() {
    let size = Zone::SheetBack.units().size();
    assert!(!items(Zone::SheetBack, size, &facts()).iter().any(|i| i.action == Action::HideView));
    assert!(items(Zone::SheetBack, size, &Facts { view_showing: true, ..facts() }).iter().any(|i| i.action == Action::HideView));
}

#[test]
fn a_line_bent_on_the_ring_reads_left_to_right_and_stays_centred_on_its_cell() {
    for middle in [0.0, 60.0, 300.0, 120.0, 180.0, 240.0] {
        let places = arc_places(&[10.0, 30.0, 50.0], 60.0, 160.0, middle);
        // Centred on the cell, and well inside its 60 degrees.
        assert!((places[1].0 - middle).abs() < 0.001, "{middle}");
        assert!(places.iter().all(|(d, _)| (d - middle).abs() < 30.0));
        // Read in order, each letter across the way the last was: x grows along the line.
        let at = |d: f32| zones::polar(160.0, d).x;
        assert!(at(places[0].0) < at(places[2].0), "{middle}: right to left");
        // Never more than a quarter turn from upright, so never upside down.
        for (_, turn) in &places {
            let upright = turn.to_degrees().rem_euclid(360.0);
            assert!(upright <= 95.0 || upright >= 265.0, "{middle}: turned {upright}");
        }
    }
}

#[test]
fn each_3d_picture_button_says_what_it_is_for_someone_new() {
    let (title, line) = caption(Action::Picture(PhotoMode::People), &facts()).unwrap();
    assert!(title.contains("3D picture") && title.contains("people"), "{title}");
    assert!(line.contains("3D"), "{line}");
    let (title, _) = caption(Action::Picture(PhotoMode::World), &facts()).unwrap();
    assert!(title.contains("3D picture") && title.contains("world"), "{title}");
    let coming = Facts { countdown: Some(2), picture_mode: Some(PhotoMode::World), ..facts() };
    assert_eq!(caption(Action::Picture(PhotoMode::World), &coming).unwrap().0, "3D picture in 2");
}

#[test]
fn everything_that_does_something_says_what_in_a_caption() {
    let all = Facts { can_call: true, can_states: true, can_light: true, music: Some(("A".into(), true)), ..facts() };
    let mut list: Vec<Item> = Zone::WHEEL.iter().chain(&Zone::QUICK_MENU).flat_map(|z| items(*z, z.units().size(), &all)).collect();
    list.extend(sheet_items(Sheet::All, &all));
    list.extend(sheet_items(Sheet::Pictures, &all));
    for item in list {
        if item.action != Action::Idle {
            assert!(caption(item.action, &all).is_some(), "{:?}", item.action);
        }
    }
}

#[test]
fn the_close_button_is_hit_before_what_it_sits_on() {
    let size = Zone::WingName.units().size();
    let vr = Facts { vr_close: true, ..facts() };
    let list = items(Zone::WingName, size, &vr);
    let close = list.iter().find(|i| i.action == Action::Hide).expect("in VR");
    assert_eq!(list[hit(&list, close.rect.center()).unwrap()].action, Action::Hide);
    assert!(items(Zone::WingName, size, &facts()).iter().all(|i| i.action != Action::Hide), "the desktop's menu closes by itself");
    assert_eq!(hit(&list, pos2(-5.0, -5.0)), None);
}

#[test]
fn the_mask_cuts_a_cell_s_shape_out_of_its_rectangle() {
    let ring = Zone::WheelAll.ring().unwrap();
    let size = ring.bounds().size();
    let px = [size.x.round() as u32, size.y.round() as u32];
    let mask = cell_mask(ring, px, 1.0);
    let at = |x: u32, y: u32| mask[(y * px[0] + x) as usize];
    let middle = ring.anchor() - ring.bounds().min.to_vec2();
    assert_eq!(at(middle.x as u32, middle.y as u32), 255);
    assert!([at(0, 0), at(px[0] - 1, 0), at(0, px[1] - 1), at(px[0] - 1, px[1] - 1)].contains(&0));
    let mut rgba = vec![200u8; mask.len() * 4];
    apply_mask(&mut rgba, &mask, px, [0, 0, px[0], px[1]]);
    let i = (middle.y as u32 * px[0] + middle.x as u32) as usize * 4;
    assert_eq!(rgba[i..i + 4], [200, 200, 200, 200]);
    assert!(rgba.chunks_exact(4).any(|c| c == [0, 0, 0, 0]));
}
/// Enzo (F13, F15): a recording starts beside VRChat's camera alone, and while one runs every menu has its Stop, which never starts anything. Every part of every menu
/// and every sheet, idle, recording and stopping.
#[test]
fn only_the_camera_starts_a_recording_and_every_menu_can_stop_one() {
    use crate::overlay::orbit::zones::Zone;
    let idle = facts();
    let recording = Facts { recording: true, recording_seconds: Some(42), capture_busy: true, ..facts() };
    let stopping = Facts { rec_stopping: true, capture_busy: true, ..facts() };
    let sheets = [Sheet::All, Sheet::Pictures, Sheet::Menu, Sheet::Worlds, Sheet::Instances, Sheet::Results, Sheet::Social, Sheet::Settings, Sheet::Tracking, Sheet::Mics, Sheet::Booster, Sheet::Closing, Sheet::Translate];
    let every = |facts: &Facts| -> Vec<(String, Action)> {
        let mut out = Vec::new();
        let zones = Zone::WHEEL.iter().chain(&Zone::QUICK_MENU).chain(&Zone::CAMERA).chain(&[Zone::QmStrip, Zone::WheelHide]);
        for zone in zones {
            out.extend(items(*zone, zone.units().size(), facts).into_iter().map(|i| (format!("{zone:?}"), i.action)));
        }
        for sheet in sheets {
            let facts = Facts { sheet: Some(sheet), ..facts.clone() };
            out.extend(items(Zone::SheetBack, Zone::SheetBack.units().size(), &facts).into_iter().map(|i| (format!("{sheet:?}'s head"), i.action)));
            out.extend(sheet_items(sheet, &facts).into_iter().map(|i| (format!("{sheet:?}"), i.action)));
        }
        // Without the capture kit, the Pictures sheet has its other row.
        let no_kit = Facts { sheet: Some(Sheet::Pictures), no_kit: true, ..facts.clone() };
        out.extend(sheet_items(Sheet::Pictures, &no_kit).into_iter().map(|i| ("Pictures without the kit".to_string(), i.action)));
        out
    };
    let starts = |facts: &Facts| every(facts).into_iter().filter(|(_, a)| *a == Action::Record).map(|(at, _)| at).collect::<Vec<_>>();
    let stops = |facts: &Facts| every(facts).into_iter().filter(|(_, a)| *a == Action::StopRecording).map(|(at, _)| at).collect::<Vec<_>>();
    assert_eq!(starts(&idle), ["CameraRecord"], "Record beside the camera, and nowhere else");
    assert!(stops(&idle).is_empty(), "nothing to stop: {:?}", stops(&idle));
    assert!(starts(&recording).is_empty(), "no start in disguise while one runs: {:?}", starts(&recording));
    let reach = stops(&recording);
    for place in ["WheelStop", "QmStop", "CameraRecord", "Pictures", "All's head", "Menu's head", "Worlds's head", "Settings's head"] {
        assert!(reach.iter().any(|at| at == place), "no Stop on {place}: {reach:?}");
    }
    // Pressed once, it says Stopping and does nothing more.
    assert!(starts(&stopping).is_empty() && stops(&stopping).is_empty(), "{:?} {:?}", starts(&stopping), stops(&stopping));
    // The head's Stop keeps clear of its close and of Hide 3D.
    for view_showing in [false, true] {
        let facts = Facts { sheet: Some(Sheet::Pictures), view_showing, ..recording.clone() };
        let head = items(Zone::SheetBack, Zone::SheetBack.units().size(), &facts);
        let stop = head.iter().find(|i| i.action == Action::StopRecording).expect("a Stop in the head").rect;
        for other in head.iter().filter(|i| i.action != Action::StopRecording) {
            assert!(!stop.intersects(other.rect), "Stop over {:?} (Hide 3D showing: {view_showing})", other.action);
        }
    }
}

/// Batch 1129 J round 2: lining up stays in reach whenever the camera's tools show: the full button while their place is a guess, a small
/// round one once it is known (no wider than it is tall, at the line's end nearest the camera), Done and Reset side by side while lining up,
/// mirrored with the tools; the demo avatar's button and a code's page still come first, and nothing of it shows on a screen.
#[test]
fn lining_up_stays_in_reach_and_offers_reset_while_under_way() {
    use crate::overlay::orbit::zones::Zone;
    let size = Zone::CameraAct.units().size();
    let with = |line_up: LineUp, right: bool| Facts { camera: CameraNow { kit: Some(true), line_up, on_the_right: right, ..Default::default() }, ..facts() };
    for right in [false, true] {
        let again = items(Zone::CameraAct, size, &with(LineUp::Again, right));
        assert_eq!(again.iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraLineUp]);
        let r = again[0].rect;
        assert!((r.width() - r.height()).abs() < 0.01, "round: {r:?}");
        assert!(if right { r.right() >= size.x - 0.01 } else { r.left() <= 0.01 }, "at the end nearest the camera ({right})");
        assert!(needed(Zone::CameraAct, &with(LineUp::Again, right)));
        let on = items(Zone::CameraAct, size, &with(LineUp::On, right));
        assert_eq!(on.iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraLineUp, Action::CameraLineUpReset]);
        assert!(!on[0].rect.intersects(on[1].rect) && on.iter().all(|i| Rect::from_min_size(Pos2::ZERO, size).contains_rect(i.rect)), "{on:?}");
    }
    assert!(!needed(Zone::CameraAct, &with(LineUp::Hidden, false)));
    let page = WebPage { url: "https://orbiters.cc/w/silent-dawn".into(), title: String::new(), state: WebState::Loading, picture: None, busy: false };
    let paged = Facts { camera: CameraNow { web: Some(page), ..with(LineUp::Again, false).camera }, ..with(LineUp::Again, false) };
    assert!(!needed(Zone::CameraAct, &paged), "a code's page over the camera: the line is left alone");
    let no_kit = Facts { no_kit: true, camera: CameraNow { kit: Some(false), demo: Some(DemoSwitch::Offered), ..with(LineUp::Again, false).camera }, ..with(LineUp::Again, false) };
    // The demo avatar is a tile beside the 3D pictures since batch 1209: the line keeps lining up.
    assert_eq!(items(Zone::CameraAct, size, &no_kit).first().map(|i| i.action), Some(Action::CameraLineUp), "lining up, the demo avatar being a tile");
    let desk = Facts { desktop: true, ..with(LineUp::Again, false) };
    assert!(!needed(Zone::CameraAct, &desk), "nothing of it on a screen");
    // What each says where it is pointed at, and the steps while lining up whatever else is pointed at.
    let pointed = |line_up, action| caption(action, &Facts { pointed: Some(action), ..with(line_up, false) }).map(|w| w.0);
    assert_eq!(pointed(LineUp::Again, Action::CameraLineUp), Some(tr("Line up with VRChat's camera").to_string()));
    assert_eq!(pointed(LineUp::On, Action::CameraLineUpReset), Some(tr("Reset").to_string()));
    let pointed_reset = Facts { pointed: Some(Action::CameraLineUpReset), ..with(LineUp::On, false) };
    assert_eq!(camera_words(&pointed_reset).map(|w| w.0), Some(tr("Reset").to_string()));
    assert_eq!(camera_words(&with(LineUp::On, false)).map(|w| w.0), Some(tr("Line up with VRChat's camera").to_string()));
}

/// Reposition (batch 1206): the round button over the camera (`camera_cluster`), not in the line under it, which lay on VRChat's
/// "Behavior" button; the line offers lining up by hand only where Reposition cannot measure or missed; its markers show only while it
/// measures; what a press came to is said under the camera, and on the button.
#[test]
fn reposition_is_the_round_button_and_says_what_its_press_came_to() {
    use super::super::camera_reposition::{Missed, Shown};
    use crate::overlay::orbit::zones::Zone;
    use orbiters_core::settings::CameraToolsOn;
    let size = Zone::CameraAct.units().size();
    let with = |shown: Option<Shown>, line_up: LineUp, right: bool| Facts { camera: CameraNow { kit: Some(true), line_up, on_the_right: right, reposition: shown, ..Default::default() }, ..facts() };
    for right in [false, true] {
        for line_up in [LineUp::Again] {
            // Reposition can measure: no line under the camera at all. Until its pattern lands (`camera_reposition::MEASURES`) it cannot,
            // and lining up by hand stays offered there.
            for shown in [Shown::Idle, Shown::Measuring, Shown::Done { by_mm: 3, deg_tenths: 4, by: super::super::camera_reposition::Method::Marks, fade: 0 }] {
                assert_eq!(needed(Zone::CameraAct, &with(Some(shown), line_up, right)), !super::super::camera_reposition::MEASURES, "{shown:?}");
            }
            // It missed: lining up by hand, a round icon alone, nearest the camera.
            let missed = with(Some(Shown::Missed(Missed::NotFound)), line_up, right);
            assert!(needed(Zone::CameraAct, &missed));
            let line = items(Zone::CameraAct, size, &missed);
            assert_eq!(line.iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraLineUp]);
            let b = line[0].rect;
            assert!((b.width() - b.height()).abs() < 0.01, "lining up by hand: round");
            assert!(if right { b.right() >= size.x - 0.01 } else { b.left() <= 0.01 }, "nearest the camera ({right})");
        }
        // The round button over the camera presses Reposition.
        let cluster = items(Zone::CameraReposition, Zone::CameraReposition.units().size(), &with(Some(Shown::Idle), LineUp::Again, right));
        assert_eq!(cluster.iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraReposition]);
        assert!(needed(Zone::CameraReposition, &with(Some(Shown::Idle), LineUp::Again, right)));
        // Where it cannot measure, and where the avatar has no N4N0: "Grab to drag" is there (batch 1235), and "Update", small, only where an
        // update would bring Reposition.
        let action = |zone: Zone, facts: &Facts| needed(zone, facts).then(|| items(zone, zone.units().size(), facts)[0].action);
        for (shown, middle, small) in [
            (None, Action::CameraDrag, None),
            (Some(Shown::NoMarks), Action::CameraDrag, Some(Action::CameraReposition)),
            (Some(Shown::Missed(Missed::NoMarks)), Action::CameraDrag, Some(Action::CameraReposition)),
            (Some(Shown::Idle), Action::CameraReposition, Some(Action::CameraDrag)),
            (Some(Shown::Measuring), Action::CameraReposition, Some(Action::CameraDrag)),
        ] {
            let facts = with(shown, LineUp::Again, right);
            assert_eq!((action(Zone::CameraReposition, &facts), action(Zone::CameraDrag, &facts)), (Some(middle), small), "{shown:?}");
        }
        // Above a hand: Center in the middle, and the tools can be dragged there too.
        let above = Facts { camera: CameraNow { tools_on: CameraToolsOn::LeftHand, ..with(Some(Shown::NoMarks), LineUp::Again, right).camera }, ..facts() };
        assert_eq!((action(Zone::CameraReposition, &above), action(Zone::CameraDrag, &above)), (Some(Action::CameraToolsOn(CameraToolsOn::Camera)), Some(Action::CameraDrag)));
        // While lining up by hand: Done and Reset only.
        let on = items(Zone::CameraAct, size, &with(Some(Shown::Idle), LineUp::On, right));
        assert_eq!(on.iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraLineUp, Action::CameraLineUpReset]);
    }
    // The pattern zone only while our markers are up (a press by the avatar's marks alone shows none of ours).
    use super::super::camera_reposition::PATTERN_UP;
    PATTERN_UP.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(!needed(Zone::CameraPattern, &with(Some(Shown::Idle), LineUp::Again, false)));
    assert!(needed(Zone::CameraPattern, &with(Some(Shown::Measuring), LineUp::Again, false)));
    assert!(!needed(Zone::CameraPattern, &Facts { desktop: true, ..with(Some(Shown::Measuring), LineUp::Again, false) }), "never on a screen");
    PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(!needed(Zone::CameraPattern, &with(Some(Shown::Measuring), LineUp::Again, false)), "no markers of ours up");
    let said = |shown| camera_words(&with(Some(shown), LineUp::Again, false)).map(|w| w.0);
    // Measuring and done: the pill says it, nothing under the camera (batch 1207: the line covered VRChat's buttons; no millimetres).
    let quiet = camera_words(&with(None, LineUp::Again, false)).map(|w| w.0);
    assert_eq!(said(Shown::Measuring), quiet);
    assert_eq!(said(Shown::Done { by_mm: 14, deg_tenths: 21, by: super::super::camera_reposition::Method::Marks, fade: 0 }), quiet);
    assert_eq!(said(Shown::Missed(Missed::Recording)), Some(tr("Reposition after the 3D picture or recording").to_string()));
    assert_eq!(said(Shown::Missed(Missed::NotDrawn)), Some(tr("Upload your avatar again to reposition").to_string()));
    assert_eq!(said(Shown::Missed(Missed::NotInView)), Some(tr("Look at the camera and press again").to_string()));
    assert_eq!(said(Shown::Missed(Missed::NoMarksSeen)), Some(tr("Look at the camera and press again").to_string()));
    assert_eq!(said(Shown::Missed(Missed::Moving)), Some(tr("Hold the camera still and press again").to_string()));
    assert_eq!(reposition_words(Shown::Missed(Missed::NoMarksSeen)), reposition_words(Shown::Missed(Missed::NotInView)));
    // An avatar without N4N0's camera marks: the button says to update it; pointed at or pressed, the line says how. Nothing else meanwhile.
    assert_eq!(said(Shown::NoMarks), camera_words(&with(None, LineUp::Again, false)).map(|w| w.0));
    assert_eq!(said(Shown::Missed(Missed::NoMarks)), Some(tr("Update N4N0 on your avatar to reposition").to_string()));
    let pointed_no_marks = Facts { pointed: Some(Action::CameraReposition), ..with(Some(Shown::NoMarks), LineUp::Again, false) };
    assert_eq!(camera_words(&pointed_no_marks).map(|w| w.0), Some(tr("Update N4N0 on your avatar to reposition").to_string()));
    assert_eq!(said(Shown::Missed(Missed::LocalHidden)), Some(tr("Turn on Local User in VRChat's camera to reposition").to_string()));
    assert_eq!(said(Shown::Idle), camera_words(&with(None, LineUp::Again, false)).map(|w| w.0), "idle: nothing of its own");
    let pointed = Facts { pointed: Some(Action::CameraReposition), ..with(Some(Shown::Idle), LineUp::Again, false) };
    assert_eq!(camera_words(&pointed).map(|w| w.0), Some(tr("Reposition").to_string()));
    // Not offered (no picture to read): the line is lining up's, as before.
    assert_eq!(items(Zone::CameraAct, size, &with(None, LineUp::Again, false)).iter().map(|i| i.action).collect::<Vec<_>>(), vec![Action::CameraLineUp]);
}

/// Enzo (F16): the camera's two 3D pictures are greyed and say why where the avatar has no capture kit; not known yet says nothing. Batch
/// 1209: the two kit tiles show then alone, beside them (the demo avatar, Add N4N0 to my avatar), and the line names both ways.
/// Why a 3D picture ended with nothing in it is whole on the camera note's two lines, in every language: the page's own sentence is cut there
/// before it says what to do (seen on the pictures of 2026-12-24).
#[test]
fn what_stopped_a_3d_picture_is_whole_on_the_camera_s_note() {
    use crate::state::NoStrip;
    let font = look::font(12.0, weight::MEDIUM);
    let room = crate::overlay::orbit::zones::Zone::CameraCaption.units().width() - 24.0;
    let lines = |words: &str| (measure_wrapped(words, &font, room) / measure_wrapped("Ag", &font, room)).round();
    for lang in orbiters_i18n::Language::ALL {
        orbiters_i18n::in_language(lang, || {
            for why in [NoStrip::MaskOff, NoStrip::NoKit, NoStrip::NotDrawn, NoStrip::Unknown] {
                assert!(lines(why.note()) <= 2.0, "{lang:?} {why:?}: {}", why.note());
            }
            assert!(lines(NoStrip::MaskOff.message()) > 2.0, "{lang:?}: the page's sentence is the one that does not fit");
        });
    }
}

#[test]
fn the_camera_says_when_the_avatar_has_no_kit_and_offers_its_two_ways() {
    use crate::overlay::orbit::zones::Zone;
    let tiles = [Zone::CameraKitDemo, Zone::CameraKitAdd];
    for desktop in [false, true] {
        let unknown = Facts { desktop, no_kit: false, camera: CameraNow { kit: None, ..Default::default() }, ..facts() };
        assert_eq!(camera_words(&unknown), None, "unknown is not missing");
        let kit = Facts { desktop, no_kit: false, camera: CameraNow { kit: Some(true), ..Default::default() }, ..facts() };
        for zone in tiles {
            assert!(!needed(zone, &unknown) && !needed(zone, &kit), "{zone:?}: not while unknown or with the kit (desktop {desktop})");
        }
        let missing = Facts { desktop, no_kit: true, camera: CameraNow { kit: Some(false), demo: Some(DemoSwitch::Offered), ..Default::default() }, ..facts() };
        for zone in tiles {
            assert!(needed(zone, &missing), "{zone:?} without the kit (desktop {desktop})");
        }
        let (first, second) = camera_words(&missing).expect("it says the kit is missing");
        assert_eq!(first, tr("This avatar has no capture kit"));
        assert_eq!(second, tr(KIT_WAYS));
        let size = Zone::CameraKitDemo.units().size();
        assert_eq!(items(Zone::CameraKitDemo, size, &missing).first().map(|i| i.action), Some(Action::DemoAvatar));
        assert_eq!(items(Zone::CameraKitAdd, size, &missing).first().map(|i| i.action), Some(Action::AddKit));
        assert!(!items(Zone::CameraAct, Zone::CameraAct.units().size(), &missing).iter().any(|i| i.action == Action::DemoAvatar), "no second demo button under VRChat's");
        let busy = Facts { camera: CameraNow { demo: Some(DemoSwitch::Busy), ..missing.camera.clone() }, ..missing.clone() };
        assert_eq!(items(Zone::CameraKitDemo, size, &busy).first().map(|i| i.action), Some(Action::Idle), "a second press while it switches does nothing");
        let failed = Facts { camera: CameraNow { demo: Some(DemoSwitch::Failed("VRChat said no".into())), ..missing.camera.clone() }, ..missing.clone() };
        assert_eq!(camera_words(&failed).map(|w| w.1), Some("VRChat said no".to_string()));
        // Pointed at, a greyed 3D tile names both ways; each kit tile says what it does.
        let pointed = Facts { pointed: Some(Action::Picture(PhotoMode::People)), ..missing.clone() };
        assert_eq!(camera_words(&pointed), Some((tr("This avatar has no capture kit").to_string(), tr(KIT_WAYS).to_string())));
        let add = Facts { pointed: Some(Action::AddKit), ..missing.clone() };
        assert_eq!(camera_words(&add).map(|w| w.0), Some(tr(ADD_N4N0_TO_MY_AVATAR).to_string()));
    }
}

/// Batch 1209: the kit tiles take the slots Enzo circled, outward of the two 3D pictures on the desktop's column (left of them, level
/// with each), clear of every other tile; in a headset they sit outward of the 3D pictures, level with them, clear of the cluster.
#[test]
fn the_kit_tiles_take_the_empty_slots_beside_the_3d_pictures() {
    use crate::overlay::orbit::zones::{camera_on_screen, Zone};
    let panel = Rect::from_min_size(pos2(332.0, 185.0), vec2(616.0, 350.0));
    let placed = camera_on_screen(panel, vec2(1280.0, 720.0));
    let at = |zone: Zone| placed.iter().find(|p| p.zone == zone).unwrap_or_else(|| panic!("{zone:?} placed")).rect;
    for (kit, beside) in [(Zone::CameraKitDemo, Zone::CameraPeople), (Zone::CameraKitAdd, Zone::CameraWorld)] {
        assert!((at(kit).top() - at(beside).top()).abs() < 1.0 && (at(kit).size() - at(beside).size()).length() < 1.5, "{kit:?} level with {beside:?}, as large");
        assert!(at(kit).right() < at(beside).left(), "{kit:?} outward of {beside:?}");
        assert!((at(kit).left() - at(Zone::CameraTranslate).left()).abs() < 1.0, "{kit:?} in Translate's column");
        for other in placed.iter().filter(|p| p.zone != kit && !matches!(p.zone, Zone::CameraScan | Zone::CameraCaption | Zone::CameraShareDesk | Zone::CameraAct)) {
            assert!(!at(kit).intersects(other.rect), "{kit:?} over {:?}", other.zone);
        }
    }
    let units = |zone: Zone| zone.units();
    // In a headset: between the 3D pictures, where the length's arc is with the kit (never both), inside the cluster's width.
    assert!(units(Zone::CameraKitDemo).left() > units(Zone::CameraWorld).right() && units(Zone::CameraKitAdd).right() < units(Zone::CameraPeople).left());
    assert!(units(Zone::CameraKitDemo).right() < units(Zone::CameraKitAdd).left());
    let missing = Facts { no_kit: true, camera: CameraNow { kit: Some(false), ..Default::default() }, ..facts() };
    assert!(!needed(Zone::CameraLength, &missing) && needed(Zone::CameraKitDemo, &missing), "never with the length's arc");
    for zone in Zone::CAMERA.iter().filter(|z| z.in_camera_cluster() && !matches!(z, Zone::CameraKitDemo | Zone::CameraKitAdd | Zone::CameraLength)) {
        for kit in [Zone::CameraKitDemo, Zone::CameraKitAdd] {
            assert!(!units(kit).intersects(units(*zone)), "{kit:?} over {zone:?} in a headset");
        }
    }
}

/// Enzo (F17): the camera's QR code tile looks for a code around the camera and stops; while it looks, the words under the tiles say so, and say when VRChat's
/// camera sends no picture.
#[test]
fn the_camera_s_qr_code_says_it_is_looking_and_stops() {
    use crate::overlay::orbit::zones::Zone;
    let looking = Facts { camera: CameraNow { qr: CameraQr::Looking, ..Default::default() }, ..facts() };
    assert_eq!(items(Zone::CameraQr, Zone::CameraQr.units().size(), &looking).first().map(|i| i.action), Some(Action::CameraQr));
    assert_eq!(camera_words(&looking).map(|w| w.0), Some(tr("Looking for a QR code…").to_string()));
    let dark = Facts { camera: CameraNow { qr: CameraQr::NoPicture("Choose Stream".into()), ..Default::default() }, ..facts() };
    assert_eq!(camera_words(&dark), Some((tr("VRChat's camera sends no picture to read").to_string(), "Choose Stream".to_string())));
    assert!(!items(Zone::CameraQr, Zone::CameraQr.units().size(), &facts()).iter().any(|i| matches!(i.action, Action::Page(_))), "no page of its own");
}

/// What a part paints with the fonts it is painted with, in the language and the look now: each text's words and where its letters lie.
fn painted_texts(size: Vec2, draw: impl FnOnce(&Painter)) -> Vec<(String, Rect)> {
    painted_texts_by(size, draw, false)
}

/// [`painted_texts`] by each text's ink, not its lines' boxes: words laid by their ink (the camera cluster's "3" over its "s") overlap
/// only where their letters do.
fn painted_inks(size: Vec2, draw: impl FnOnce(&Painter)) -> Vec<(String, Rect)> {
    painted_texts_by(size, draw, true)
}

/// An interface with its fonts in, in the language and the look now. A thread keeps the last one made and makes another only for another language: its fonts are
/// most of what a small picture costs.
pub(super) fn interface() -> egui::Context {
    thread_local! {
        static KEPT: std::cell::RefCell<Option<(orbiters_i18n::Language, egui::Context)>> = const { std::cell::RefCell::new(None) };
    }
    let language = orbiters_i18n::language();
    let kept = KEPT.with(|k| k.borrow().as_ref().filter(|(of, _)| *of == language).map(|(_, ctx)| ctx.clone()));
    let ctx = kept.unwrap_or_else(|| {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        KEPT.with(|k| *k.borrow_mut() = Some((language, ctx.clone())));
        ctx
    });
    orbiters_ui::follow(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

fn painted_texts_by(size: Vec2, draw: impl FnOnce(&Painter), by_ink: bool) -> Vec<(String, Rect)> {
    let ctx = interface();
    let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), ..Default::default() };
    let mut draw = Some(draw);
    let mut full = ctx.run_ui(input(), |ui| {
        if let Some(draw) = draw.take() {
            draw(ui.painter());
        }
        super::super::retro::pass(ui.ctx(), ui.layer_id(), size);
    });
    fn walk(shape: &Shape, out: &mut Vec<(String, Rect)>, by_ink: bool) {
        match shape {
            Shape::Vec(list) => list.iter().for_each(|s| walk(s, out, by_ink)),
            Shape::Text(t) => {
                let text = t.galley.job.text.clone();
                // Icons are glyphs of their own, laid by their middle.
                if !text.trim().is_empty() && !text.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c)) {
                    let ink = t.galley.rows.iter().map(|r| r.visuals.mesh_bounds.translate(r.pos.to_vec2())).filter(|r| r.is_positive()).reduce(|a, b| a.union(b));
                    let rect = if by_ink { ink.unwrap_or(t.galley.rect) } else { t.galley.rect };
                    out.push((text, rect.translate(t.pos.to_vec2())));
                }
            }
            _ => {}
        }
    }
    full.textures_delta.clear();
    let mut out = Vec::new();
    for clipped in &full.shapes {
        walk(&clipped.shape, &mut out, by_ink);
    }
    out
}

/// Enzo, batch 1205, in the headset: on All tools the tile pointed at was said in the head under "Servers working" and "CPU 0 % · GPU 0 %". There the two pills
/// float over the window's top edge, as wide as their words, ending where its close ends, clear of it; the head keeps Quit everything as its power sign and
/// gives the rest to what is pointed at, whose words lie whole before it, in every language and both looks, with a status up or not. On a screen, where that is
/// said in the band under the tabs, the pills stay in the head and nothing floats.
#[test]
fn the_status_and_usage_pills_float_over_every_page_and_leave_its_head_to_what_is_pointed_at() {
    // Every sheet, with a name it opens with.
    const EVERY_SHEET: &[(Sheet, &str)] = &[
        (Sheet::All, "All tools"), (Sheet::Pictures, "Media"), (Sheet::Menu, "YouTube"), (Sheet::Worlds, "Worlds in 3D"), (Sheet::Instances, "Instances"),
        (Sheet::Results, "YouTube"), (Sheet::Settings, "Settings"), (Sheet::Tracking, "VR settings"), (Sheet::Mics, "Your microphones"), (Sheet::Booster, "FPS booster"), (Sheet::Closing, "Closing effect"),
        (Sheet::Translate, "Translation"), (Sheet::VideoHistory, "History"), (Sheet::AvatarGun, "Avatar gun"), (Sheet::PublicAvatars, "Public Avatars"), (Sheet::Social, "Social"),
        (Sheet::ServiceStatus, "VRChat servers"), (Sheet::Footprint, "Footprint"),
    ];
    use orbiters_core::settings::MenuLook;
    use orbiters_i18n::Language;
    let mut failures = Vec::new();
    for look in [MenuLook::Modern, MenuLook::Retro] {
        set_style(&OrbitSettings { theme: look, ..Default::default() });
        for language in Language::ALL {
            orbiters_i18n::in_language(language, || {
                let back = crate::overlay::orbit::vr::sheet_place(Zone::SheetBack);
                for (desktop, pointed, cpu) in [(false, Action::Pictures, Some(3.0)), (false, Action::Page(Target::YouTube), None), (false, Action::PublicAvatars, Some(41.0)), (true, Action::Pictures, Some(3.0)), (true, Action::Settings, None)] {
                    let size = if desktop { vec2(704.0, 445.5) } else { back.logical() };
                    let at = |what: &str| format!("{look:?} {} desktop {desktop} {pointed:?} {what}", language.tag());
                    let vr = Facts { desktop, sheet: Some(Sheet::All), sheet_title: "All tools".into(), pointed: Some(pointed), corner: Corner { cpu_percent: cpu, gpu_percent: cpu.map(|c| c * 2.0), ..Default::default() }, ..facts() };
                    let head_items = items(Zone::SheetBack, size, &vr);
                    if head_items.iter().any(|i| matches!(i.look, Look::ServicePill | Look::MemoryPill)) {
                        failures.push(at("a pill is still in the head"));
                    }
                    // Floating: over the top edge, ending at the close's right, its pills whole and apart inside it.
                    let Some(place) = corner_place(&vr, size.x) else {
                        failures.push(at("nothing floats"));
                        continue;
                    };
                    let close = head(&vr, size.x).close;
                    if place.bottom() > -CORNER_LIFT + 0.01 || (place.right() - close.right()).abs() > 0.01 || place.left() < 0.0 {
                        failures.push(at(&format!("floats at {place:?}")));
                    }
                    let pills = corner_float_items(&vr, place.width(), place.height());
                    let whole = Rect::from_min_size(pos2(0.0, 0.0), place.size());
                    // (Status and the bug, always.)
                    let expected = 2 + usize::from(cpu.is_some());
                    if pills.len() != expected || pills.iter().any(|p| !whole.expand(0.01).contains_rect(p.rect)) || pills.windows(2).any(|w| w[0].rect.intersects(w[1].rect)) {
                        failures.push(at(&format!("its pills {:?} in {whole:?}", pills.iter().map(|p| p.rect).collect::<Vec<_>>())));
                    }
                    // The pointed tile's words lie before every button left in the head (Quit everything, the way to VRChat's menus, close). On a screen
                    // they are said in the band under the tabs.
                    if desktop {
                        continue;
                    }
                    let caption = caption(pointed, &vr).expect("a tile says what it does");
                    let texts = painted_texts(size, |p| paint(p, Zone::SheetBack, size, &vr, None, None));
                    let buttons: Vec<Rect> = head_items.iter().filter(|i| i.look != Look::HeadBack).map(|i| i.rect).collect();
                    // (The retro look letters its words in capitals.)
                    let (name, what) = (caption.0.to_lowercase(), caption.1.to_lowercase());
                    let said: Vec<&(String, Rect)> = texts
                        .iter()
                        .filter(|(t, _)| {
                            let t = t.trim_end_matches('…').to_lowercase();
                            !t.trim().is_empty() && (name.starts_with(&t) || what.starts_with(&t))
                        })
                        .collect();
                    if said.is_empty() {
                        failures.push(at("the pointed tile is not said in the head"));
                    }
                    for (t, r) in said {
                        if let Some(b) = buttons.iter().find(|b| b.intersects(*r)) {
                            failures.push(at(&format!("{t:?} at {r:?} under a button at {b:?}")));
                        }
                    }
                }
                // Batch 1206 (Enzo: "it would be nice to be able to see it in all the other menus", on the desktop): every page, on a screen and in a
                // headset, has them over its top edge, ending at its close, and none in its head.
                for desktop in [false, true] {
                    let width = if desktop { 704.0 } else { back.logical().x };
                    for (sheet, title) in EVERY_SHEET {
                        let other = Facts { desktop, sheet: Some(*sheet), sheet_title: (*title).into(), corner: Corner { cpu_percent: Some(12.0), gpu_percent: Some(30.0), ..Default::default() }, ..facts() };
                        let close = head(&other, width).close;
                        match corner_place(&other, width) {
                            Some(place) if place.bottom() <= -CORNER_LIFT + 0.01 && (place.right() - close.right()).abs() < 0.01 && place.left() >= 0.0 => {}
                            place => failures.push(format!("{look:?} {} desktop {desktop} {sheet:?}: floats at {place:?}", language.tag())),
                        }
                        if items(Zone::SheetBack, vec2(width, 445.5), &other).iter().any(|i| matches!(i.look, Look::ServicePill | Look::MemoryPill)) {
                            failures.push(format!("{look:?} {} desktop {desktop} {sheet:?}: a pill in the head", language.tag()));
                        }
                    }
                }
            });
        }
    }
    set_style(&OrbitSettings::default());
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Enzo, 2026-11-11 (F2, IMG1): in French the head's title began under its Back, Hide 3D ran out of its pill into Around you, Search YouTube out of both ends of its
/// pill. In every language and both looks, on a headset and a screen, what each control says is painted inside it, whole (no ellipsis on a control: it is made as
/// wide as its words, or they are said shorter); text of no control lies inside the part and on none. Letters, not rectangles: what is measured is what is painted.
/// The Media page's "Show" and the line before it: the line ran through the word in Russian, French and German (batch 1236).
#[test]
fn the_gallery_filter_s_word_is_clear_of_its_line_and_of_the_buttons() {
    use orbiters_core::settings::MenuLook;
    use orbiters_i18n::Language;
    let _alone = super::super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let facts = Facts { sheet: Some(Sheet::Pictures), ..facts() };
    let buttons = sheet_items(Sheet::Pictures, &facts).iter().filter(|i| matches!(i.look, Look::Picture(_) | Look::Record)).map(|i| i.rect.right()).fold(0.0, f32::max);
    assert!(buttons > 0.0);
    for look in [MenuLook::Modern, MenuLook::Retro] {
        set_style(&OrbitSettings { theme: look, ..Default::default() });
        for language in Language::ALL {
            orbiters_i18n::in_language(language, || {
                let mut line = 0.0;
                let texts = painted_texts(vec2(1024.0, 576.0), |p| {
                    line = filter_marks(p).1;
                    paint_sheet(p, Sheet::Pictures, &facts, None, None);
                });
                let (word, rect) = texts.iter().find(|(s, _)| s.to_lowercase() == filter_word().0.to_lowercase()).unwrap_or_else(|| panic!("{look:?} {language:?}: the word is not painted"));
                assert!(rect.left() >= line + 8.0, "{look:?} {language:?} {word}: from {} with the line at {line}", rect.left());
                assert!(line >= buttons + 8.0, "{look:?} {language:?} {word}: the line at {line}, the buttons end at {buttons}");
            });
        }
    }
    set_style(&OrbitSettings::default());
}

#[test]
fn what_each_control_says_is_painted_inside_it_in_every_language() {
    use orbiters_core::settings::MenuLook;
    use orbiters_i18n::Language;
    let _alone = super::super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let videos = (0..4).map(|i| VideoTile { id: String::new(), title: format!("Rain sounds for sleeping {i} hours, a long title that wraps"), channel: "Calm Channel".into(), duration: Some("3:02:11".into()), picture: None }).collect::<Vec<_>>();
    let base = Facts {
        n4n0: true,
        music: Some(("DJ Brace - 2016 DMC Online Finals (Winning Routine)".into(), true)),
        music_times: Some((364, 364)),
        volume: Some((0, false)),
        can_copy_playing: true,
        can_drop_playing: true,
        can_states: true,
        can_light: true,
        can_call: true,
        videos,
        videos_for: "rain sounds".into(),
        ..facts()
    };
    let mut failures = Vec::new();
    for look in [MenuLook::Modern, MenuLook::Retro] {
        set_style(&OrbitSettings { theme: look, ..Default::default() });
        for language in Language::ALL {
            orbiters_i18n::in_language(language, || {
                for desktop in [false, true] {
                    let at = |what: &str| format!("{look:?} {} {} {what}", language.tag(), if desktop { "screen" } else { "headset" });
                    // The head of every sheet, with and without a capture showing, with what plays.
                    let sheets = [
                        (Sheet::All, "All tools"),
                        (Sheet::Worlds, "Worlds in 3D"),
                        (Sheet::Pictures, "Media"),
                        (Sheet::Instances, "Instances"),
                        (Sheet::Social, "Ask N4N0"),
                        (Sheet::Results, "YouTube"),
                        (Sheet::Menu, "Avatar state"),
                        (Sheet::Menu, "World feedback"),
                        (Sheet::Settings, "Settings"),
                    ];
                    let size = Zone::SheetBack.units().size();
                    for (sheet, title) in sheets {
                        for (showing, small) in [(false, false), (true, false), (true, true)] {
                            let facts = Facts { desktop, sheet: Some(sheet), sheet_title: title.into(), view_showing: showing, view_small: small, ..base.clone() };
                            let controls = items(Zone::SheetBack, size, &facts);
                            let texts = painted_texts(size, |p| paint(p, Zone::SheetBack, size, &facts, None, None));
                            check(&at(&format!("head of {title}, capture {showing} small {small}")), &controls, &texts, size, &mut failures);
                        }
                    }
                    // The way back from VRChat's menus, as large as the head lays it.
                    let facts = Facts { desktop, sheet: Some(Sheet::Pictures), peek: true, ..base.clone() };
                    let pill = peek_place(&facts, size.x);
                    let controls = items(Zone::SheetPeek, pill.size(), &facts);
                    let texts = painted_texts(pill.size(), |p| paint(p, Zone::SheetPeek, pill.size(), &facts, None, None));
                    check(&at("Show Orbiters"), &controls, &texts, pill.size(), &mut failures);
                    // All tools, what plays at 0 and 100 and muted, and YouTube's results.
                    let page = vec2(1024.0, 576.0);
                    // With every accessory (two rows of narrow tiles) and with few (wide tiles with a line under their names).
                    for (volume, few) in [((0, false), false), ((100, false), false), ((40, true), true)] {
                        let facts = Facts { desktop, sheet: Some(Sheet::All), sheet_title: "All tools".into(), volume: Some(volume), can_states: !few, can_light: !few, can_call: !few, ..base.clone() };
                        let mut controls = sheet_items(Sheet::All, &facts);
                        // YouTube's search, a pill on its card.
                        let card = controls.iter().find(|i| i.action == Action::Page(Target::YouTube)).map(|i| i.rect).expect("YouTube's card");
                        controls.push(Item { action: Action::Page(Target::YouTube), rect: hero_search(card), look: Look::Heading("search") });
                        let texts = painted_texts(page, |p| paint_sheet(p, Sheet::All, &facts, None, None));
                        check(&at(&format!("All tools, volume {volume:?}")), &controls, &texts, page, &mut failures);
                        // The volume's thumb never on its buttons.
                        let panel = controls.iter().find(|i| matches!(i.look, Look::NowPlaying)).map(|i| i.rect).expect("what plays");
                        let bar = volume_bar(panel);
                        for b in controls.iter().filter(|i| matches!(i.action, Action::Volume(_))) {
                            for level in [bar.left(), bar.right()] {
                                let thumb = Rect::from_center_size(pos2(level, bar.center().y), Vec2::splat(16.0));
                                if thumb.intersects(b.rect) {
                                    failures.push(format!("{}: the volume's thumb at {level} is on its button {:?}", at("All tools"), b.rect));
                                }
                            }
                        }
                    }
                    // A video playing on Media's sheet (batch 1218): loading, playing an hour long, paused, at its end, silent, unable to play.
                    let clip = Clip { sound: true, playing: true, position: 3725.0, duration: 4000.0, volume: 0.4, size: [640, 360], ..Default::default() };
                    let video: Gallery = [Recent { title: "After The Rain".into(), kind: RecentKind::Video, ..Default::default() }].into_iter().collect();
                    for (what, clip) in [
                        ("loading", Clip { loading: true, playing: false, ..clip.clone() }),
                        ("playing", clip.clone()),
                        ("paused", Clip { playing: false, ..clip.clone() }),
                        ("ended", Clip { playing: false, ended: true, ..clip.clone() }),
                        ("silent", Clip { sound: false, ..clip.clone() }),
                        ("failed", Clip { failed: true, ..Default::default() }),
                    ] {
                        let facts = Facts { desktop, sheet: Some(Sheet::Pictures), sheet_title: "Media".into(), recent: video.clone(), opened: Some(0), clip: Some(clip), ..base.clone() };
                        let controls = sheet_items(Sheet::Pictures, &facts);
                        let texts = painted_texts(page, |p| paint_sheet(p, Sheet::Pictures, &facts, None, None));
                        check(&at(&format!("Media's video {what}")), &controls, &texts, page, &mut failures);
                    }
                    // VR settings: its cards, and the smoothing's rows, their names before their sliders, their values after them, one off.
                    for on_page in [SpacePage::Cards, SpacePage::Strengths, SpacePage::Buttons, SpacePage::Shows, SpacePage::Avatar] {
                        let space = SpaceFacts { page: on_page, status: crate::vr_space::SpaceStatus { moved: Some((1.4, 30.0)), ..Default::default() }, ..Default::default() };
                        let facts = Facts { desktop, sheet: Some(Sheet::Tracking), sheet_title: "VR settings".into(), tracking: Some((true, [0, 35, 78], "Smoothing your devices now".into())), space, ..base.clone() };
                        let controls = sheet_items(Sheet::Tracking, &facts);
                        let texts = painted_texts(page, |p| paint_sheet(p, Sheet::Tracking, &facts, None, None));
                        check(&at(&format!("VR settings, {on_page:?}")), &controls, &texts, page, &mut failures);
                    }
                    let facts = Facts { desktop, sheet: Some(Sheet::Results), sheet_title: "YouTube".into(), ..base.clone() };
                    let controls = sheet_items(Sheet::Results, &facts);
                    let texts = painted_texts(page, |p| paint_sheet(p, Sheet::Results, &facts, None, None));
                    check(&at("YouTube's results"), &controls, &texts, page, &mut failures);
                }
            });
        }
    }
    set_style(&OrbitSettings::default());
    assert!(failures.is_empty(), "{} texts out of their controls:\n{}", failures.len(), failures.join("\n"));

    /// Each text in the smallest control its middle is on, whole, a point and a half of slack for a letter's edge; one in no control in the part and on none.
    fn check(scene: &str, items: &[Item], texts: &[(String, Rect)], size: Vec2, failures: &mut Vec<String>) {
        // A line box is a little taller than its letters.
        const SLACK: f32 = 1.5;
        let part = Rect::from_min_size(pos2(0.0, 0.0), size).expand(SLACK);
        for (text, rect) in texts {
            let ink = rect.shrink2(vec2(0.0, (rect.height() * 0.12).min(3.0)));
            let home = items.iter().filter(|i| i.rect.contains(ink.center()) && !matches!(i.look, Look::NowPlaying | Look::Hero { .. } | Look::Video(_) | Look::Visit(_) | Look::VisitHead)).min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
            match home {
                Some(item) if !item.rect.expand(SLACK).contains_rect(ink) => failures.push(format!("{scene}: {text:?} at {ink:?} out of its {:?} {:?}", item.look, item.rect)),
                // A control's words are whole: it is as wide as they are, or they are said shorter.
                Some(item) if text.ends_with('\u{2026}') && matches!(item.look, Look::HeadTab { .. } | Look::HideView | Look::SmallView | Look::PeekWord | Look::PlayingLink { .. } | Look::VideoCopy(_) | Look::VideoDrop | Look::VideoPlay(_) | Look::Small { .. } | Look::SocialButton(_) | Look::Heading(_)) => {
                    failures.push(format!("{scene}: {text:?} cut on its {:?}", item.look))
                }
                Some(_) => {}
                None => {
                    if !part.contains_rect(ink) {
                        failures.push(format!("{scene}: {text:?} at {ink:?} out of the part {size:?}"));
                    }
                    // What no control says is on none of them (a title under its Back).
                    let pressable = |i: &&Item| i.action != Action::Idle && !matches!(i.look, Look::NowPlaying | Look::Hero { .. } | Look::Video(_) | Look::Visit(_) | Look::Back | Look::BigPicture(_) | Look::ClipView | Look::Capture(_));
                    if let Some(item) = items.iter().filter(pressable).find(|i| i.rect.shrink(SLACK).intersects(ink)) {
                        failures.push(format!("{scene}: {text:?} at {ink:?} lies on its {:?} {:?}", item.look, item.rect));
                    }
                }
            }
        }
    }
}

/// Batch 1206: the camera's cluster in a headset, in every language and every state (idle, each pointed, counting, flying, no kit, the
/// timer's "…", recording and its start and stop, QR looking and failing, Translation's stages, above either hand): every word whole, in
/// its part, under its own button and on no other, and no two words on each other.
#[test]
fn the_camera_cluster_s_words_fit_in_every_language_and_state() {
    use crate::state::{TranslateState, TranslateStatus};
    use orbiters_core::settings::{CameraToolsOn, Photo3dLength};
    use orbiters_i18n::Language;
    use orbiters_n4n0_core::menu::PhotoMode;
    let idle = Facts { desktop: false, vr_close: true, camera: CameraNow { kit: Some(true), ..Default::default() }, ..facts() };
    let camera = |change: &dyn Fn(&mut CameraNow)| {
        let mut c = idle.camera.clone();
        change(&mut c);
        Facts { camera: c, ..idle.clone() }
    };
    let translating = |state: TranslateState| {
        let mut f = idle.clone();
        f.translate.camera = true;
        f.translate.status = TranslateStatus { state, ..Default::default() };
        f
    };
    let mut states: Vec<(String, Facts)> = vec![
        ("idle".into(), idle.clone()),
        ("timer off".into(), Facts { timer: 0, ..idle.clone() }),
        ("timer 10, 8 s".into(), Facts { timer: 10, length: Photo3dLength::Full, ..idle.clone() }),
        ("countdown".into(), Facts { countdown: Some(10), timer: 10, picture_mode: Some(PhotoMode::People), capture_busy: true, ..idle.clone() }),
        ("flying".into(), Facts { picture_flying: true, picture_mode: Some(PhotoMode::World), capture_busy: true, ..idle.clone() }),
        ("no kit".into(), Facts { no_kit: true, camera: CameraNow { kit: Some(false), demo: Some(DemoSwitch::Offered), ..Default::default() }, ..idle.clone() }),
        ("more".into(), camera(&|c| c.more = true)),
        ("recording".into(), Facts { recording: true, recording_seconds: Some(42), capture_busy: true, ..idle.clone() }),
        ("starting".into(), Facts { rec_starting: true, capture_busy: true, ..idle.clone() }),
        ("stopping".into(), Facts { rec_stopping: true, capture_busy: true, ..idle.clone() }),
        ("qr looking".into(), camera(&|c| c.qr = CameraQr::Looking)),
        ("qr unclear".into(), camera(&|c| c.qr = CameraQr::Unclear)),
        ("left hand".into(), camera(&|c| c.tools_on = CameraToolsOn::LeftHand)),
        ("reposition".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Idle))),
        ("repositioning".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Measuring))),
        ("repositioned".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Done { by_mm: 14, deg_tenths: 21, by: super::super::camera_reposition::Method::Marks, fade: 0 }))),
        ("reposition missed".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::NotFound)))),
        ("reposition no marks".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::NoMarks))),
        ("reposition missed NotInView".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::NotInView)))),
        ("reposition missed Moving".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::Moving)))),
        ("reposition missed NoMarks".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::NoMarks)))),
        ("reposition missed LocalHidden".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::LocalHidden)))),
        ("reposition missed Recording".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::Recording)))),
        ("reposition missed NotDrawn".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::NotDrawn)))),
        ("reposition missed NoMarksSeen".into(), camera(&|c| c.reposition = Some(super::super::camera_reposition::Shown::Missed(super::super::camera_reposition::Missed::NoMarksSeen)))),
        ("right hand".into(), camera(&|c| c.tools_on = CameraToolsOn::RightHand)),
        ("dragging".into(), camera(&|c| c.dragging = true)),
    ];
    for state in [TranslateState::Starting, TranslateState::LoadingTranslator, TranslateState::Aim { camera: true }, TranslateState::Looking, TranslateState::Translating(2)] {
        states.push((format!("translate {state:?}"), translating(state)));
    }
    let mut failures = Vec::new();
    for language in Language::ALL {
        orbiters_i18n::in_language(language, || {
            for (name, base) in &states {
                let hand = base.camera.tools_on.hand();
                let places: Vec<zones::Placed> = match hand {
                    Some(h) => zones::camera_cluster_on_hand(h).into_iter().filter(|p| p.zone.in_camera_cluster()).collect(),
                    None => Zone::CAMERA.iter().filter(|z| z.in_camera_cluster()).map(|z| zones::in_units(*z)).collect(),
                };
                for placed in places {
                    let zone = placed.zone;
                    if !needed(zone, base) {
                        continue;
                    }
                    let size = placed.rect.size();
                    let controls = items(zone, size, base);
                    assert!(!controls.is_empty(), "{name}: {zone:?} needed but empty");
                    // Each control pointed at in turn, and none.
                    for pointed in std::iter::once(None).chain(controls.iter().map(|i| Some(i.action))) {
                        let facts = Facts { pointed, ..base.clone() };
                        let controls = items(zone, size, &facts);
                        let hover = pointed.and_then(|a| controls.iter().position(|i| i.action == a));
                        let texts = painted_inks(size, |p| paint(p, zone, size, &facts, hover, None));
                        let at = format!("{} {name} {zone:?} pointed {pointed:?}", language.tag());
                        let part = Rect::from_min_size(pos2(0.0, 0.0), size).expand(1.5);
                        for (i, (text, rect)) in texts.iter().enumerate() {
                            let ink = rect.shrink2(vec2(0.0, (rect.height() * 0.12).min(3.0)));
                            let stage = crate::translate_words::camera_tile(&facts.translate).word;
                            if text.ends_with('\u{2026}') && text.as_str() != tr("Stopping…") && text.as_str() != tr("Starting…") && text.as_str() != tr("Repositioning…") && *text != stage {
                                failures.push(format!("{at}: {text:?} is cut"));
                            }
                            if !part.contains_rect(ink) {
                                failures.push(format!("{at}: {text:?} at {ink:?} leaves the part {size:?}"));
                            }
                            for (other, o) in &texts[i + 1..] {
                                // A label's own soft edge (`camera_cluster::soft_text`): dark copies of it up to 1.6 units off on every
                                // side, so two of them up to 3.2 apart.
                                if other == text && (o.center() - rect.center()).length() < 4.0 {
                                    continue;
                                }
                                let o = o.shrink2(vec2(0.0, (o.height() * 0.12).min(3.0)));
                                if ink.shrink(1.0).intersects(o.shrink(1.0)) {
                                    failures.push(format!("{at}: {text:?} lies on {other:?}"));
                                }
                            }
                        }
                    }
                }
            }
        });
    }
    failures.dedup();
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

/// Batch 1235 (the owner's picture: the page's keys lay on the assistant's words): with the keys up, N4N0's words, its question, what it is doing and
/// "hears nothing" all end over the keys, and their buttons too; a question that would not show whole there puts the keys away.
#[test]
fn nothing_of_the_conversation_lies_under_the_keys() {
    let social = |keys| SocialFacts { keys, typing: keys, open: SocialKey::N4n0, ..Default::default() };
    let base = Facts { sheet: Some(Sheet::Social), talk: TalkNow::Ready, social: social(true), ..Facts::default() };
    let cases = [
        base.clone(),
        Facts { talk_question: Some("Boop someone?".into()), talk_question_id: Some(1), ..base.clone() },
        Facts { talk_doing: Some("Looking".into()), ..base.clone() },
        Facts { talk: TalkNow::Silent, talk_mic: "Made-up microphone".into(), ..base.clone() },
        Facts { talk_retry: Some((1, "No answer".into(), true)), ..base.clone() },
    ];
    for facts in cases {
        let keys = sheet_items(Sheet::Social, &facts).into_iter().filter(|i| matches!(i.look, Look::SocialKeyCap(_))).map(|i| i.rect.top()).fold(f32::MAX, f32::min);
        assert!(keys < f32::MAX, "the keys show");
        assert!(talk_foot(&facts) + 4.0 <= keys && talk_bottom(&facts) <= talk_foot(&facts), "{:?}: words to {}, keys from {keys}", facts.talk, talk_bottom(&facts));
        for item in talk_items(&facts) {
            assert!(item.rect.bottom() + 4.0 <= keys, "{:?} is over the keys", item.look);
        }
        let without = Facts { social: social(false), ..facts.clone() };
        assert!(talk_bottom(&without) > talk_bottom(&facts), "and lower again once they are away");
    }
    assert!(talk_question_fits_over_keys("Boop someone?"));
    assert!(!talk_question_fits_over_keys(&"Invite everyone who is in the room with you now. ".repeat(8)));
}

/// Second Mac pass (2026-12-21; Windows too): the line over N4N0's composer is one sentence of the catalog in every case, never pieces joined
/// with " · ": Japanese showed a lone 「ボタンで」 ("by the button") over the talk button, its verb in another widget.
#[test]
fn the_talk_line_is_one_whole_sentence_in_every_language() {
    use orbiters_i18n::{in_language, Language};
    let cases = [
        Facts { talk: TalkNow::Ready, ..Facts::default() },
        Facts { talk: TalkNow::Ready, wake_word: Some("N4N0".into()), ..Facts::default() },
        Facts { talk: TalkNow::Waiting, talk_auto: true, ..Facts::default() },
        Facts { talk: TalkNow::Ready, talk_auto: true, wake_word: Some("N4N0".into()), ..Facts::default() },
    ];
    for language in Language::ALL {
        in_language(language, || {
            for facts in &cases {
                let line = talk_hint(facts);
                assert!(!line.is_empty() && !line.contains(" \u{b7} "), "{language:?}: {line:?}");
                if let Some(word) = &facts.wake_word {
                    assert!(line.contains(word.as_str()), "{language:?}: {line:?}");
                }
            }
            if language == Language::Ja {
                assert_eq!(talk_hint(&cases[0]), "ボタンで：押して話し、もう一度押します");
            }
        });
    }
}

/// Batch 1222: a capture open on a screen's sheet is looked at, shared and opened in the window from there, each control in its own place; one whose 3D is being made
/// shows how far that is, with nothing to turn yet, and is shared once it is made (batch 1332). A photo opened has Share too, in a headset and on a screen.
#[test]
fn a_capture_on_a_screen_s_sheet_has_its_steps_and_one_being_made_says_so() {
    let tile = |kind| Recent { title: "Palm Bay".into(), kind, ..Default::default() };
    let facts = |kind, desktop| Facts { desktop, recent: [tile(kind), tile(RecentKind::Capture)].into_iter().collect(), sheet: Some(Sheet::Pictures), opened: Some(0), ..Facts::default() };
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
    let made = facts(RecentKind::Capture, true);
    let items = sheet_items(Sheet::Pictures, &made);
    for action in [Action::ShareOpened, Action::SeeInApp, Action::FullView] {
        assert_eq!(items.iter().filter(|i| i.action == action).count(), 1, "{action:?}");
        assert!(caption(action, &made).is_some(), "{action:?} says what it does");
    }
    let buttons: Vec<_> = items.iter().filter(|i| !matches!(i.look, Look::BigPicture(_))).collect();
    for (k, a) in buttons.iter().enumerate() {
        assert!(page.contains_rect(a.rect), "{a:?}");
        assert!(buttons[k + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{a:?}");
    }
    assert!(page.contains_rect(live_place(&made)));
    let full = Facts { view_full: true, ..made.clone() };
    assert_eq!(live_place(&full), page);
    assert_eq!(sheet_items(Sheet::Pictures, &full).iter().filter(|i| !matches!(i.look, Look::BigPicture(_))).map(|i| i.action).collect::<Vec<_>>(), [Action::FullView]);

    let being_made = Facts { recent_making: vec![(0, Some(0.42))], ..facts(RecentKind::NoView, true) };
    let items = sheet_items(Sheet::Pictures, &being_made);
    assert!(!items.iter().any(|i| i.action == Action::FullView), "nothing to turn yet");
    assert!(items.iter().any(|i| i.action == Action::SeeInApp) && items.iter().any(|i| i.action == Action::ShareOpened));
    assert_ne!(sheet_how(&being_made), sheet_how(&made), "nothing to drag yet");
    let gallery = Facts { opened: None, ..being_made.clone() };
    let says = |facts: &Facts| caption(Action::Capture(0), facts).expect("its caption").1;
    assert_ne!(says(&gallery), says(&Facts { recent_making: Vec::new(), ..gallery.clone() }), "a press opens it, and it says so");
    assert_ne!(says(&Facts { desktop: false, ..gallery.clone() }), says(&Facts { desktop: false, recent_making: Vec::new(), ..gallery }), "in a headset its own buttons are for the making: when, or stop");

    for desktop in [false, true] {
        let photo = facts(RecentKind::Picture, desktop);
        let items = sheet_items(Sheet::Pictures, &photo);
        let share = items.iter().find(|i| i.action == Action::ShareOpened).expect("a photo's Share");
        assert!(page.contains_rect(share.rect) && share.rect.height() >= 44.0);
        assert_eq!(hit(&items, share.rect.center()).map(|i| items[i].action), Some(Action::ShareOpened));
        assert!(items.iter().filter(|i| !matches!(i.look, Look::BigPicture(_) | Look::ShareOpened)).all(|i| !i.rect.intersects(share.rect)));
        assert!(!items.iter().any(|i| matches!(i.action, Action::SeeInApp | Action::FullView)));
    }
}

/// The page leaves the 3D view's place clear when that is drawn straight to the screen, and only then: what is painted there would hide it.
#[test]
fn the_page_is_clear_over_a_view_drawn_straight_to_the_screen() {
    let recent = [Recent { title: "Palm Bay".into(), kind: RecentKind::Capture, ..Default::default() }].into_iter().collect();
    let view = OpenedView { straight: true, ..Default::default() };
    let facts = Facts { desktop: true, recent, sheet: Some(Sheet::Pictures), opened: Some(0), opened_view: Some(view.clone()), ..Facts::default() };
    let alpha = |facts: &Facts, at: Pos2| {
        let mut canvas = crate::overlay::Canvas::zoomed(1024, 576, 1.0).in_orbit_look();
        canvas.paint(0.0, |p| paint_sheet(p, Sheet::Pictures, facts, None, None));
        canvas.pixels()[(at.y as usize * 1024 + at.x as usize) * 4 + 3]
    };
    let at_middle = |facts: &Facts| alpha(facts, live_place(facts).center());
    assert_eq!(at_middle(&facts), 0);
    assert_eq!(alpha(&facts, live_place(&facts).left_center() - vec2(20.0, 0.0)), 255, "the page round it is whole");
    assert_eq!(at_middle(&Facts { view_full: true, ..facts.clone() }), 0);
    let failed = Facts { opened_view: Some(OpenedView { failed: Some("no".into()), ..view }), ..facts.clone() };
    assert_eq!(at_middle(&failed), 255, "it says why instead");
    assert_eq!(at_middle(&Facts { opened_view: Some(OpenedView::default()), ..facts }), 255, "its picture while the view gets ready");
}
