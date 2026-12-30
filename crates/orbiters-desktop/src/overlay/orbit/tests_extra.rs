#[allow(unused_imports)]
use super::*;

#[cfg(test)]
mod desktop_wanted_tests {
    /// On a Mac the panels are wanted for the person's own VRChat under the engine, and for nothing else: not one on the network, not with both menus off (their camera's
    /// tiles are not there), and no more once it ended.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_s_panels_follow_its_own_vrchat() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert!(!super::wanted_on_desktop(&snap), "no game");
        snap.vrchat.running = true;
        snap.vrchat.remote = true;
        assert!(!super::wanted_on_desktop(&snap), "a VRChat on the network");
        snap.launcher.desktop_game = Some(4242);
        assert!(super::wanted_on_desktop(&snap), "this Mac's, one on the network or none");
        (snap.vrchat.running, snap.vrchat.remote) = (false, false);
        assert!(super::wanted_on_desktop(&snap));
        snap.settings.orbit.wheel = false;
        assert!(super::wanted_on_desktop(&snap), "around the Quick Menu");
        snap.settings.orbit.quick_menu = false;
        assert!(!super::wanted_on_desktop(&snap), "both off, the camera's tiles still on");
        snap.launcher.home_features = Some(Default::default());
        snap.settings.orbit.mac_mouse_and_camera = true;
        assert!(super::wanted_on_desktop(&snap), "the camera notice for Home's game");
        assert!(!snap.video_recording());
        snap.settings.orbit.mac_mouse_and_camera = false;
        assert!(!super::wanted_on_desktop(&snap));
        snap.launcher.camera = true;
        assert!(super::wanted_on_desktop(&snap), "and its engine gives VRChat's camera");
        snap.settings.orbit.camera_tiles = false;
        assert!(!super::wanted_on_desktop(&snap));
        snap.settings.orbit.wheel = true;
        snap.launcher.desktop_game = None;
        assert!(!super::wanted_on_desktop(&snap), "it ended");
    }

    /// Batch 1304: VRChat's menus are followed on the screen while something of ours goes round one, or while something else hangs on them: live
    /// translation (nothing is drawn over a menu), and the camera's tools as long as nothing says whether the camera is open.
    #[test]
    fn vrchats_menus_are_followed_only_for_what_needs_them() {
        use crate::panels_wanted::follows_menus;
        for (on, settings) in crate::where_shown::eight() {
            for camera in [false, true] {
                for said in [None, Some(false), Some(true)] {
                    assert_eq!(follows_menus(&settings, camera, said), on[0] || on[1] || camera && said.is_none(), "{on:?}, camera {camera} {said:?}");
                }
            }
            let mut reads = settings.clone();
            (reads.translate.enabled, reads.translate.window_on) = (true, true);
            assert_eq!(follows_menus(&reads, false, None), on[0] || on[1] || orbiters_core::here::HERE.window_text);
        }
    }

    /// verify-r15: translation on keeps the desktop's process (which shows its translations) with every menu and the camera's tiles off; off, nothing does.
    #[test]
    fn translation_alone_keeps_the_desktop_s_process() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        // (a Mac's: Home's own game, by its process)
        snap.launcher.desktop_game = Some(1);
        snap.settings.orbit.camera_tiles = false;
        snap.settings.orbit.wheel = false;
        snap.settings.orbit.quick_menu = false;
        let menus_off = !snap.settings.orbit.any();
        snap.settings.translate.enabled = true;
        snap.settings.translate.window_on = true;
        if menus_off {
            assert_eq!(super::wanted_on_desktop(&snap), orbiters_core::here::HERE.window_text, "translation on, menus off");
            assert!(super::wanted_on_desktop(&snap) || !cfg!(any(windows, target_os = "macos")), "read on Windows and on a Mac");
            snap.settings.translate.enabled = false;
            assert!(!super::wanted_on_desktop(&snap), "nothing wanted");
        }
    }

    /// REC-07: with every menu, the camera's tiles and translation off, a desktop video's badge still needs the desktop's process:
    /// it runs while that video starts or records, and not after.
    #[cfg(windows)]
    #[test]
    fn a_desktop_video_keeps_the_process_that_shows_its_badge() {
        if !orbiters_core::here::HERE.desktop_panels {
            return;
        }
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        snap.settings.orbit.camera_tiles = false;
        snap.settings.orbit.wheel = false;
        snap.settings.orbit.quick_menu = false;
        snap.settings.translate.enabled = false;
        if snap.settings.orbit.any() {
            return;
        }
        assert!(!super::wanted_on_desktop(&snap), "nothing wanted");
        snap.video_rec.desktop_badge = true;
        for state in [crate::state::VideoRecState::Starting, crate::state::VideoRecState::Recording] {
            snap.video_rec.state = state;
            assert!(super::wanted_on_desktop(&snap), "{state:?}: its badge's process runs");
        }
        snap.video_rec.state = crate::state::VideoRecState::Idle;
        assert!(!super::wanted_on_desktop(&snap), "ended");
    }

    /// verify2-r15 S5: the service's request for N4N0's menu has exactly one host whatever runs: VRChat in VR (SteamVR running), the SteamVR
    /// overlay's menu; VRChat in desktop mode, with SteamVR running or not, the desktop's panels, whose process then runs.
    #[test]
    fn the_menu_request_has_one_host_by_vrchat_s_mode() {
        if !orbiters_core::here::HERE.desktop_panels {
            return;
        }
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        // (a Mac's VRChat is known by the engine's launcher of it)
        snap.launcher.desktop_game = Some(1);
        assert!(snap.settings.orbit.any(), "menus around VRChat's are on by default");
        // (SteamVR running, VRChat's desktop mode); VRChat in VR needs SteamVR.
        for (steamvr, desktop) in [(false, true), (true, true), (true, false)] {
            snap.steamvr.running = steamvr;
            snap.n4n0.desktop_mode = desktop;
            // The SteamVR overlay's menu runs while SteamVR does; the desktop's process while it is wanted.
            let vr_host = steamvr && crate::overlay::menu::serves_menu_request(&snap);
            let desktop_host = super::wanted_on_desktop(&snap) && super::desktop_serves_menu_request(&snap);
            assert!(vr_host != desktop_host, "SteamVR {steamvr}, desktop mode {desktop}: the SteamVR menu {vr_host}, the desktop's {desktop_host}");
            assert_eq!(desktop_host, desktop, "the host follows VRChat's mode");
        }
    }
}


#[cfg(test)]
mod social_search {
    use super::*;
    use orbiters_core::launcher::{Friend, LauncherState, Presence, Source, Whereabouts};

    fn snapshot() -> Snapshot {
        let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let mut l = LauncherState { source: Source::SignedIn { user_id: "usr_cccccccc-cccc-cccc-cccc-cccccccccccc".into(), name: "Me".into() }, ..Default::default() };
        for (i, name) in ["Amber Sample", "Quiet Kite", "Nova Sample", "Kite Runner"].iter().enumerate() {
            let presence = if i % 2 == 0 { Presence::InGame } else { Presence::Offline };
            l.friends.push(Friend { id: format!("usr_00000000-0000-4000-8000-{i:012}"), name: (*name).into(), presence, whereabouts: if i % 2 == 0 { Whereabouts::Private } else { Whereabouts::Offline }, ..Default::default() });
        }
        orbiters_core::launcher_feed::regroup(&mut l, &[]);
        snap.launcher.set(l);
        snap
    }

    #[test]
    fn the_search_takes_the_keys_until_someone_is_opened() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let mut snap = snapshot();
        panels.open = Some(Around::QuickMenu);
        panels.facts.sheet = Some(Sheet::Social);
        panels.facts.gallery_scroll = 300.0;
        let act = |panels: &mut Panels, action: Action, snap: &Snapshot| panels.act(action, snap, &mut Pressed::default());
        act(&mut panels, Action::SocialFind, &snap);
        assert!(panels.social.typing && panels.social.finding);
        for c in "kitx".chars() {
            act(&mut panels, Action::SocialType(c), &snap);
        }
        act(&mut panels, Action::SocialBackspace, &snap);
        assert_eq!(panels.social.search, "kit", "the page's keys type in the search, as they are");
        assert!(panels.social.draft.is_empty(), "not in the message");
        assert_eq!(panels.facts.gallery_scroll, 0.0, "what it finds shows from the first");
        let found: Vec<String> = panels.facts_of(&snap).social.rows.iter().filter(|r| r.header.is_none()).map(|r| r.name.clone()).collect();
        assert_eq!(found, vec!["Kite Runner".to_string(), "Quiet Kite".into()], "both found, in the window's sections (offline both)");
        // The composer's field pressed: the keys write the message again.
        act(&mut panels, Action::SocialWrite, &snap);
        act(&mut panels, Action::SocialType('h'), &snap);
        assert_eq!((panels.social.search.as_str(), panels.social.draft.as_str()), ("kit", "H"));
        // Back in the search, cleared, then the computer's keys: a name and Enter opens the first found, and lets the keys go.
        act(&mut panels, Action::SocialFind, &snap);
        act(&mut panels, Action::SocialFindClear, &snap);
        assert!(panels.social.search.is_empty() && panels.social.typing);
        let seen = panels.social_keys_seen.unwrap_or(0);
        snap.n4n0.keys = vec![(seen + 1, orbiters_n4n0_core::menu::KeyInput::Text("nova".into())), (seen + 2, orbiters_n4n0_core::menu::KeyInput::Enter)];
        panels.social_turn(&snap);
        assert_eq!(panels.social.search, "nova");
        assert_eq!(panels.social.open, panels::SocialKey::Person(panels::share_sheet::person_key("usr_00000000-0000-4000-8000-000000000002")));
        assert!(!panels.social.typing && !panels.social.finding, "the conversation shows, the keys let go");
        assert_eq!(panels.facts_of(&snap).social.head.0, "Nova Sample");
        // A person picked from what was found lets the keys go too, the search kept.
        act(&mut panels, Action::SocialFind, &snap);
        act(&mut panels, Action::SocialPick(panels::SocialKey::N4n0), &snap);
        assert!(!panels.social.typing && !panels.social.finding);
        assert_eq!(panels.social.search, "nova");
    }
}

#[cfg(test)]
mod review_gallery_follow {
    use super::*;
    fn entry(n: usize) -> LoadedRecent { let key = PathBuf::from(format!("anchor-{n}.png")); LoadedRecent { source: crate::worlds::Picture::Shot { path: key.clone(), size: 1, width: 64 }, key, world_id: String::new(), title: n.to_string(), image: None, asked: false, has_view: false, session: false, picture: false, video: None, taken: (1000-n) as u64, modified: 0, aspect: [0.75, 1.8, 1.0][n%3], at: None } }
    #[test]
    fn review_an_intentional_filter_reset_starts_at_the_top() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        panels.open = Some(Around::QuickMenu); panels.facts.sheet = Some(Sheet::Pictures);
        panels.facts.gallery_filter = panels::GalleryFilter::Captures;
        panels.recents.loaded = (0..27).map(|n| { let mut e = entry(n); if n >= 9 { e.session = true; e.has_view = true; } e }).collect();
        panels.recents.arrange(panels::GalleryFilter::Captures, snap.settings.photos_layout, None);
        panels.recents.seen = Some((0, crate::worlds::picture_revision())); panels.recents.listed = Some(Instant::now());
        panels.facts.recent = panels.recents.shown.clone();
        assert_eq!(panels.facts.recent[0].dir, PathBuf::from("anchor-9.png"));
        panels.act(Action::Filter(panels::GalleryFilter::All), &snap, &mut Pressed::default());
        panels.follow(&snap, 0);
        assert_eq!(panels.facts.recent[0].dir, PathBuf::from("anchor-0.png"));
        assert_eq!((panels.facts.gallery_scroll, panels.gallery_to), (0.0, 0.0), "a deliberate filter change is not progressive insertion");
    }
    #[test]
    fn review_follow_preserves_the_top_source_during_insertion_and_an_active_drag() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        panels.open = Some(Around::QuickMenu); panels.facts.sheet = Some(Sheet::Pictures);
        panels.recents.loaded = (3..21).map(entry).collect();
        panels.recents.arrange(panels::GalleryFilter::All, snap.settings.photos_layout, None);
        panels.recents.seen = Some((0, crate::worlds::picture_revision()));
        panels.facts.recent = panels.recents.shown.clone();
        let before = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(0)).unwrap().rect.top();
        panels.drag = Some(Drag::new(0.0, Some(Action::Capture(0)), false));
        let (tx, rx) = mpsc::channel(); panels.recents.rx = Some(rx); tx.send((0..21).map(entry).collect()).unwrap();
        panels.follow(&snap, 0);
        let n = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-3.png")).unwrap();
        let after = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(n)).unwrap().rect.top();
        assert_eq!(after, before, "incoming entries moved the top visible source");
        assert!(panels.facts.gallery_scroll > 0.0);
        assert_eq!(panels.drag.unwrap().scroll, panels.facts.gallery_scroll, "the held drag must inherit the anchor correction");
        let neighbor = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-4.png")).unwrap();
        let old_y = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(neighbor)).unwrap().rect.top();
        let (tx, rx) = mpsc::channel(); panels.recents.rx = Some(rx); tx.send((0..21).filter(|n| *n != 3).map(entry).collect()).unwrap();
        panels.follow(&snap, 0);
        let neighbor = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-4.png")).unwrap();
        assert_eq!(panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(neighbor)).unwrap().rect.top(), old_y, "removing the anchor must preserve its nearest surviving neighbor");
        assert_eq!(panels.drag.unwrap().scroll, panels.facts.gallery_scroll);

    }
}

/// Social's faces for one part (batch 1202): each face it may show is asked of [`faces::Faces`] (read off this thread), and the ones ready are
/// made textures of the part's own (`load`), kept in its `pictures` by whose and which version, the versions before let go. The rest show
/// their initial meanwhile.
#[allow(clippy::too_many_arguments)]
/// The avatar the gun holds, as the settings say: its address and picture.

#[cfg(test)]
mod desktop_typing_audit_tests {
    use super::*;
    use orbiters_n4n0_core::menu::KeyInput;
    use std::sync::Arc;

    fn desktop_panels() -> (Panels, Snapshot) {
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let mut p = Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        p.facts.desktop = true;
        p.worlds_here = true;
        p.takeover_place = Some(zones::Placed {
            zone: Zone::Takeover,
            rect: egui::Rect::from_min_size(pos2(0.0, 44.0), vec2(1024.0, 576.0)),
            center: pos2(512.0, 332.0),
            unit: 1.0,
        });
        p.back_place = Some(zones::Placed {
            zone: Zone::SheetBack,
            rect: egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 620.0)),
            center: pos2(512.0, 310.0),
            unit: 1.0,
        });
        p.set_open(Some(zones::Around::QuickMenu), Vec::new(), &snap);
        (p, snap)
    }

    fn send_keys(panels: &mut Panels, snap: &mut Snapshot, inputs: &[KeyInput]) {
        let base = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        snap.n4n0.keys = inputs.iter().enumerate().map(|(i, k)| (base + 1 + i as u32, k.clone())).collect();
        panels.menu_turn(snap);
        panels.social_turn(snap);
    }

    /// Audit of every overlay text field kind on desktop:
    /// 1) Avatar search (Shift+L types "L" without closing; Escape leaves field first; no on-screen keyboard)
    /// 2) World search & World feedback compose
    /// 3) YouTube search & N4N0 menu typing
    /// 4) Social composer & Social search
    #[test]
    fn every_overlay_text_field_captures_keys_and_hides_on_screen_keyboard_on_desktop() {
        // 1. Public Avatars search
        let (mut p, mut snap) = desktop_panels();
        let mut out = Pressed::default();
        p.act(Action::PublicAvatars, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars));
        assert!(!p.typing(), "not focused until field clicked");
        p.act(Action::PublicAvatarField, &snap, &mut out);
        assert!(p.typing(), "field_focused reports true so keys::capture swallows Shift+L from VRChat");
        let facts = p.facts_of(&snap);
        assert!(!facts.public_avatars.keys, "no on-screen keyboard in desktop mode");
        assert!(!panels::sheet_items(Sheet::PublicAvatars, &facts).iter().any(|i| matches!(i.action, Action::PublicAvatarKey(_))));
        send_keys(&mut p, &mut snap, &[
            KeyInput::Text("L".into()),
            KeyInput::Text("axy".into()),
            KeyInput::Left,
            KeyInput::Text("é".into()),
            KeyInput::End,
            KeyInput::Backspace,
            KeyInput::Enter,
        ]);
        assert_eq!(p.avatars.query(), "Laxé");
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars), "Shift+L never closes the overlay");
        // Escape leaves the field first while keeping the sheet open.
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves avatar search focus");
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars), "first Escape keeps sheet open");

        // 2. World search
        p.act(Action::Worlds, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Worlds));
        p.menu_turn(&snap); // prime worlds' key watermark on open turn
        if let Some(w) = p.stage.worlds.as_mut() {
            w.panel.page = crate::overlay::worlds::panel::Page::Typing;
        }
        p.report_menu();
        assert!(p.typing(), "world search typing captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("L".into()), KeyInput::Text("oft".into()), KeyInput::Home, KeyInput::Delete, KeyInput::Text("L".into())]);
        assert_eq!(p.stage.worlds.as_ref().unwrap().panel.query, "Loft");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves world search typing");
        assert_eq!(p.facts.sheet, Some(Sheet::Worlds));

        // 3. World feedback compose
        if let Some(w) = p.stage.worlds.as_mut() {
            w.panel.page = crate::overlay::worlds::panel::Page::Compose(crate::overlay::worlds::panel::Compose::Comment);
        }
        p.report_menu();
        assert!(p.typing(), "world comment compose captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Nice!".into()), KeyInput::SelectAll, KeyInput::Cut, KeyInput::Text("Great".into())]);
        assert_eq!(p.stage.worlds.as_ref().unwrap().panel.draft, "Great");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves world compose");

        // 4. YouTube search (Sheet::Menu, Page::Search)
        p.act(Action::Page(Target::YouTube), &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Menu));
        assert!(p.typing(), "YouTube search starts focused on desktop");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Lofi".into()), KeyInput::Left, KeyInput::Text(" ".into())]);
        assert_eq!(p.stage.host.menu.query, "Lof i");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "first Escape leaves YouTube search focus");
        assert_eq!(p.facts.sheet, Some(Sheet::Menu), "YouTube search page stays open after first Escape");

        // 5. N4N0 menu Page::Type (e.g. StateName / Suggestion)
        p.stage.host.menu.open();
        p.stage.host.menu.page = Page::Type;
        p.menu_typing = true;
        p.report_menu();
        assert!(p.typing(), "N4N0 Page::Type captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Cat".into()), KeyInput::Home, KeyInput::Text("My ".into())]);
        assert_eq!(p.stage.host.menu.typed, "My Cat");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Page::Type");

        // 6. Social composer & 7. Social search
        p.act(Action::Social, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Social));
        p.act(Action::SocialWrite, &snap, &mut out);
        assert!(p.typing(), "Social composer captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Hello".into()), KeyInput::SelectAll, KeyInput::Text("Hi!".into())]);
        assert_eq!(p.social.draft, "Hi!");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Social composer");
        assert_eq!(p.facts.sheet, Some(Sheet::Social));

        p.act(Action::SocialFind, &snap, &mut out);
        assert!(p.typing(), "Social search captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Laxy".into()), KeyInput::Left, KeyInput::Delete]);
        assert_eq!(p.social.search, "Lax");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Social search");
        assert_eq!(p.facts.sheet, Some(Sheet::Social));
    }

    /// Regression for batch 1210: `Sheet::VideoHistory` cleared `stage.host.dirty` nowhere, so once
    /// `stage.host.dirty` was set (on opening the sheet), every turn at rest repainted the full page. And scrolling a sheet
    /// must only dirty `Zone::Takeover`, never `Zone::SheetBack` or the side wing panels in `self.list`.
    #[test]
    fn video_history_at_rest_does_not_repaint_continuously() {
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let backend: Ctl = std::sync::Arc::new(crate::screenshot::Still);
        let mut p = Panels::new(backend, 1.0, true);
        let client = egui::vec2(1280.0, 720.0);
        p.takeover_place = zones::place(Zone::Takeover, client);
        p.back_place = zones::place(Zone::SheetBack, client);
        p.set_open(Some(Around::QuickMenu), zones::layout(Around::QuickMenu, client), &snap);
        p.history.stand_in(panels::history_sheet::sample(60, 1_800_000_000));
        p.open_sheet(Sheet::VideoHistory, panels::history_sheet::TITLE, &snap);
        // Settle the initial two paints (first paint + font atlas settle).
        for _ in 0..4 {
            p.follow(&snap, 0);
            p.step_springs(0.05);
            p.paint(&snap, |_, _| {});
        }
        // Now at rest with no input: zero Takeover paints across 20 turns.
        let mut takeover_paints = 0usize;
        for _ in 0..20 {
            p.follow(&snap, 0);
            p.step_springs(0.016);
            p.paint(&snap, |panel, _| {
                if panel.zone == Zone::Takeover {
                    takeover_paints += 1;
                }
            });
        }
        assert_eq!(takeover_paints, 0, "VideoHistory must not repaint at rest");
        assert!(!p.stage.host.dirty, "stage.host.dirty cleared once VideoHistory painted");
        // Scrolled: the page alone paints.
        let mut list_paints = 0usize;
        for _ in 0..10 {
            p.wheel(-1.0);
            p.step_springs(0.016);
            p.follow(&snap, 0);
            p.paint(&snap, |panel, _| if panel.zone == Zone::Takeover { takeover_paints += 1 } else { list_paints += 1 });
        }
        assert!(takeover_paints >= 5, "Takeover must repaint while scrolling (got {takeover_paints})");
        assert_eq!(list_paints, 0, "SheetBack and wing panels must stay clean while scrolling Takeover");
    }
}

/// Batch 1213: the Media page shows a picture or video the moment it is saved.
#[cfg(test)]
mod b1213_media_tests {
    use super::*;

    fn video(key: &str, title: &str, taken: u64) -> LoadedRecent {
        let v = crate::controller::video_rec::VideoMeta {
            path: PathBuf::from(key),
            content_id: None,
            world_id: String::new(),
            world_name: title.into(),
            instance: None,
            taken,
            duration_s: 75.0,
            width: 1920,
            height: 1080,
            thumbnail: None,
            people: Vec::new(),
            notes: String::new(),
            favorite: false,
        };
        video_recent(&v, None)
    }

    /// A VRChat picture saved in a month folder while the page shows: at its top about a second later, by itself. It waited for something else to
    /// make the page look again (nothing watched VRChat's folders, and a list read again waited five seconds). What is
    /// promised is asked of the page itself: that it looks three quarters of a second after it was first told, at the latest, and lists at once
    /// ([`news_of_the_library_is_listed_again_within_a_second`]). How long a busy computer then takes is not (1.51 s in all, once in 33).
    #[test]
    fn a_picture_saved_while_the_page_shows_is_at_its_top_by_itself() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        // A picture folder of its own (an added one, as the settings name them): the test's shared Pictures\VRChat is other tests' (the devices'
        // pictures count what is in it).
        let vrchat = std::env::temp_dir().join(format!("orbiters-b1213-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&vrchat);
        std::fs::create_dir_all(&vrchat).unwrap();
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings { picture_folders: vec![vrchat.clone()], ..Default::default() }, &[]);
        panels.open = Some(Around::QuickMenu);
        panels.facts.sheet = Some(Sheet::Pictures);
        // The page opens and lists what is there.
        let began = Instant::now();
        while panels.recents.seen.is_none() || panels.recents.rx.is_some() {
            panels.follow(&snap, 0);
            assert!(began.elapsed() < Duration::from_secs(20), "the first list never came");
            std::thread::sleep(Duration::from_millis(10));
        }
        // The first walk of the folders over, and its own news taken.
        let mut quiet = 0;
        while quiet < 10 {
            panels.follow(&snap, 0);
            quiet = if crate::worlds::picture_scan_running() || panels.recents.rx.is_some() { 0 } else { quiet + 1 };
            assert!(began.elapsed() < Duration::from_secs(60), "the first walk never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        let month = vrchat.join("2099-01");
        std::fs::create_dir_all(&month).unwrap();
        let path = month.join("VRChat_2099-01-01_12-00-00.000_96x64.png");
        let saved = Instant::now();
        image::RgbaImage::from_fn(96, 64, |x, y| image::Rgba([7, x as u8, y as u8, 255])).save(&path).unwrap();
        let (mut told, mut looked, mut longest_turn, mut turn) = (None, None, Duration::ZERO, Instant::now());
        loop {
            longest_turn = longest_turn.max(turn.elapsed());
            turn = Instant::now();
            panels.follow(&snap, 0);
            match (told, panels.media_news.first) {
                (None, Some(at)) => told = Some(at),
                (Some(at), None) => looked = looked.or(Some(at.elapsed())),
                _ => {}
            }
            if panels.facts.recent.first().is_some_and(|r| r.dir == path) {
                break;
            }
            assert!(saved.elapsed() < Duration::from_secs(20), "not at the top after {:?}: {:?}", saved.elapsed(), panels.facts.recent.iter().take(3).map(|r| &r.dir).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("at the top after {:?}, looked {looked:?} after it was told, longest turn {longest_turn:?}", saved.elapsed());
        // (A Mac may give no notice: it looks by itself every second.)
        assert!(told.is_some() || !cfg!(windows), "the folder told of nothing");
        assert!(told.is_none() || looked.is_some_and(|after| after <= super::recents::MEDIA_AT_LAST + longest_turn * 2), "looked {looked:?} after it was told, longest turn {longest_turn:?}");
        let _ = std::fs::remove_file(&path);
        // Nothing of it left running for the tests after it (some count the process's handles).
        let began = Instant::now();
        while crate::worlds::picture_scan_running() || panels.recents.rx.is_some() {
            panels.follow(&snap, 0);
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&vrchat);
    }

    /// The library said a capture ended: the list is read again at once, not five seconds after the last time.
    #[test]
    fn news_of_the_library_is_listed_again_within_a_second() {
        fn two(_: &std::path::Path, _: &[PathBuf]) -> Vec<LoadedRecent> {
            vec![video("a.mp4", "A", 2), video("b.mp4", "B", 1)]
        }
        // The rest between two readings is the promise (it was five seconds once); how long a busy computer then takes is not.
        const { assert!(super::recents::LIST_AGAIN.as_millis() < 1000) };
        let mut recents = Recents { lister: Some(two), ..Default::default() };
        let wait = |recents: &mut Recents, version: (u64, u64)| {
            let began = Instant::now();
            while !recents.follow(version, std::path::Path::new(""), &[], None) {
                assert!(began.elapsed() < Duration::from_secs(20), "version {version:?} was never listed");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut recents, (0, 0));
        wait(&mut recents, (1, 0));
        wait(&mut recents, (1, 1));
    }

    /// The system's notices are acted on once they have gone quiet, only while the gallery shows (a notice out of it waits for it), and where the
    /// system gives none the folders are looked at every few seconds while it shows.
    #[test]
    fn media_news_waits_for_quiet_and_for_the_gallery() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut news = MediaNews::default();
        assert!(!news.due(Some(0), true, ms(0)), "nothing told");
        assert!(!news.due(Some(1), true, ms(10)), "told, not quiet yet");
        assert!(!news.due(Some(2), true, ms(200)), "told again: the quiet starts again");
        assert!(news.due(Some(2), true, ms(460)), "quiet");
        news.looked();
        assert!(!news.due(Some(2), true, ms(900)));
        assert!(!news.due(Some(3), false, ms(1000)), "out of the gallery");
        assert!(!news.due(Some(3), false, ms(5000)), "still out of it");
        assert!(news.due(Some(3), true, ms(5010)), "it waited for the gallery");
        news.looked();
        assert!(!news.due(Some(3), false, ms(10000)));
        assert_eq!(news.due(Some(3), true, ms(10001)), cfg!(target_os = "macos"));
        // Files that land without a pause: looked at all the same, three quarters of a second after the first, and as long after that look.
        let mut busy = MediaNews::default();
        assert!(!busy.due(Some(0), true, ms(0)));
        let mut looks = Vec::new();
        for n in 1..=40 {
            if busy.due(Some(n), true, ms(n * 50)) {
                looks.push(n * 50);
                busy.looked();
            }
        }
        assert_eq!(looks, [800, 1600]);
        let mut polled = MediaNews::default();
        assert!(!polled.due(None, false, ms(0)), "no look out of the gallery");
        assert!(polled.due(None, true, ms(0)), "a look as the gallery shows");
        polled.looked();
        let period = if cfg!(target_os = "macos") { 1000 } else { 4000 };
        assert!(!polled.due(None, true, ms(period - 1)));
        assert!(polled.due(None, true, ms(period)), "when the next look is due");
    }

    /// A video is a tile of its own, never one place's photos with pictures of the same name; it plays in the window and goes with no invite.
    #[test]
    fn a_video_is_its_own_tile_and_never_a_picture_to_send() {
        use panels::{GalleryFilter, RecentKind};
        let mut picture = video("shot.png", "Lounge", 10);
        picture.video = None;
        let mut recents = Recents { loaded: vec![video("clip.mp4", "Lounge", 12), video("clip2.mp4", "Lounge", 11), picture], seen: Some((0, 0)), ..Default::default() };
        recents.arrange(GalleryFilter::All, Default::default(), None);
        assert_eq!(recents.shown.iter().map(|r| (r.dir.clone(), r.count)).collect::<Vec<_>>(), [(PathBuf::from("clip.mp4"), 1), (PathBuf::from("clip2.mp4"), 1), (PathBuf::from("shot.png"), 1)]);
        assert_eq!(recents.loaded[0].kind(), RecentKind::Video);
        assert!(recents.arrange(GalleryFilter::Captures, Default::default(), None) || recents.shown.is_empty());
        assert!(recents.shown.is_empty(), "videos are not 3D pictures");
    }

    /// Astra 1214 SOC-07: another picture folder chosen, nothing in either changed: the list is read again for the new folders
    /// at once (the version alone did not change), and a listing of the old ones still on its way is not taken.
    #[test]
    fn other_folders_are_listed_at_once_and_the_old_listing_is_dropped() {
        static LET_GO: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());
        fn by_folder(_: &std::path::Path, folders: &[PathBuf]) -> Vec<LoadedRecent> {
            let name = folders.first().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            if name == "slow" {
                drop(LET_GO.1.wait_while(LET_GO.0.lock().unwrap(), |let_go| !*let_go));
            }
            vec![video(&format!("{name}.mp4"), &name, 1)]
        }
        let mut recents = Recents { lister: Some(by_folder), ..Default::default() };
        let keys = |r: &Recents| r.loaded.iter().map(|l| l.key.clone()).collect::<Vec<_>>();
        let until = |recents: &mut Recents, folder: &str| {
            let began = Instant::now();
            let folders = [PathBuf::from(folder)];
            while !recents.follow((0, 0), std::path::Path::new(""), &folders, None) {
                assert!(began.elapsed() < Duration::from_secs(20), "{folder} was not listed");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(&mut recents, "first");
        assert_eq!(keys(&recents), [PathBuf::from("first.mp4")]);
        until(&mut recents, "second");
        assert_eq!(keys(&recents), [PathBuf::from("second.mp4")], "the new folder's, with the same version");
        // A slow listing of a folder left at once for another: only the last one's list is taken.
        recents.follow((0, 0), std::path::Path::new(""), &[PathBuf::from("slow")], None);
        until(&mut recents, "third");
        *LET_GO.0.lock().unwrap() = true;
        LET_GO.1.notify_all();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(3));
            recents.follow((0, 0), std::path::Path::new(""), &[PathBuf::from("third")], None);
            assert_eq!(keys(&recents), [PathBuf::from("third.mp4")]);
        }
    }
}
