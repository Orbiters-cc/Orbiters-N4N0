/// A card's menu row of a capture: what it offers, says and takes in each state of its reconstruction.
#[test]
fn a_cards_menu_says_where_its_reconstruction_stands() {
    use super::{again_row, Menu, Offer};
    let (menu, label, _, why) = again_row(Offer::Start { again: true }, true).unwrap();
    assert_eq!((menu, label.as_str(), why), (Menu::Reconstruct, "Reconstruct again", None));
    let (menu, label, _, why) = again_row(Offer::Start { again: false }, false).unwrap();
    assert_eq!((menu, label.as_str(), why), (Menu::Reconstruct, "Reconstruct", None));
    let blocked = Offer::Blocked { again: true, reason: "why", short: "capture files deleted" };
    let (menu, label, _, why) = again_row(blocked, true).unwrap();
    assert_eq!((menu, label.as_str(), why), (Menu::Reconstruct, "Reconstruct again", Some("capture files deleted")), "dim, and why");
    assert!(again_row(Offer::Blocked { again: false, reason: "why", short: "no keyframes" }, false).is_none(), "without a 3D view its card says why");
    let (menu, label, _, why) = again_row(Offer::Running { fraction: 0.42, stage: "Training splats" }, true).unwrap();
    assert_eq!((menu, label.as_str(), why), (Menu::StopReconstruct, "Stop reconstruction · 42%", None));
    let (menu, label, _, why) = again_row(Offer::Waiting { hint: "Starts in a moment" }, true).unwrap();
    assert_eq!((menu, label.as_str(), why), (Menu::Unqueue, "Waiting · cancel", None));
}

/// REC-13: every video opened from a new group kept up to six more profile pictures for as long as the gallery lived,
/// and a picture missing once stayed missing. The kept set is bounded, and a miss is looked for again later.
#[test]
fn kept_profile_pictures_of_video_viewers_are_bounded_and_misses_are_looked_for_again() {
    use super::{KeptFaces, KEPT_FACES_CAP, KEPT_FACE_MISS_RETRY};
    let mut faces = KeptFaces::<u32>::default();
    let t0 = std::time::Instant::now();
    let mut reads = 0;
    // Two hundred viewers, six people each, all different.
    for open in 0..200u32 {
        for p in 0..6u32 {
            let user = format!("usr_{open}_{p}");
            assert_eq!(faces.get_or_read(&user, t0 + std::time::Duration::from_millis((open * 6 + p) as u64), || { reads += 1; Some(open) }), Some(open));
        }
    }
    assert_eq!(reads, 1200);
    assert!(faces.entries.len() <= KEPT_FACES_CAP, "{} pictures kept", faces.entries.len());
    // The latest viewer's faces are still there without a new read.
    let late = t0 + std::time::Duration::from_secs(2);
    assert_eq!(faces.get_or_read("usr_199_0", late, || panic!("read again")), Some(199));
    // A missing picture: not read again at once, read again once the wait is over, and then shown.
    assert_eq!(faces.get_or_read("usr_new", late, || None), None);
    assert_eq!(faces.get_or_read("usr_new", late + std::time::Duration::from_secs(1), || panic!("read again at once")), None);
    assert_eq!(faces.get_or_read("usr_new", late + KEPT_FACE_MISS_RETRY, || Some(7)), Some(7));
}

use super::*;

/// Mac round 2: a shared picture whose world Orbiters does not list comes with the world's id for a name (the server's
/// capture items fall back to it). Its group is titled by Orbiters' real name when there is one, else by what this
/// computer knows (its captures of the world, its visits), else "Unnamed world": never `wrld_…`. Made-up worlds.
#[test]
fn a_shared_picture_s_world_is_named_never_by_its_id() {
    use orbiters_core::shares::World;
    let id = "wrld_00000000-0000-4000-8000-0000000000aa";
    let world = |name: &str| World { id: id.into(), name: name.into(), thumbnail_url: None };
    assert_eq!(controller::item_world_name(&world("Sample Lounge")), Some("Sample Lounge"));
    assert_eq!(controller::item_world_name(&world(id)), None, "the id is no name");
    assert_eq!(controller::item_world_name(&world("wrld_11111111-2222-4333-8444-555555555555")), None, "nor another id");
    assert_eq!(controller::item_world_name(&world("  ")), None);
    assert_eq!(controller::shared_world_name(&world(id), |_| None), tr("Unnamed world"));
    assert_eq!(controller::shared_world_name(&world(id), |asked| (asked == id).then(|| "Sample Lounge".to_string())), "Sample Lounge");
    assert_eq!(controller::shared_world_name(&world("Sample Lounge"), |_| Some("Other".into())), "Sample Lounge", "Orbiters' own first");
    assert_eq!(controller::shared_world_name(&World::default(), |_| None), tr("Pictures without a world"));
    assert_eq!(controller::remote_entry(orbiters_core::shares::Item { world: world(id), ..Default::default() }).world_name, tr("Unnamed world"));

    // What this computer knows: a capture of the world here, else its visit history (a file of the test's), else nothing.
    let root = std::env::temp_dir().join(format!("orbiters-gallery-world-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let history_file = root.join("visited-worlds.json");
    let mut visits = orbiters_core::visited::History::default();
    visits.worlds.insert(id.into(), orbiters_core::visited::WorldVisits { name: Some("Sample Lounge (visited)".into()), visits: vec![1] });
    visits.save(&history_file).unwrap();
    let local = |name: &str| Entry { world_id: id.into(), world_name: name.into(), ..controller::remote_entry(Default::default()) };
    let mut history = None;
    assert_eq!(known_world_name(&[local("Sample Lounge (captured)")], &mut history, Some(&history_file), id).as_deref(), Some("Sample Lounge (captured)"));
    assert!(history.is_none(), "the history is read only when needed");
    assert_eq!(known_world_name(&[local(tr("Unnamed world"))], &mut history, Some(&history_file), id).as_deref(), Some("Sample Lounge (visited)"));
    let mut history = None;
    assert_eq!(known_world_name(&[], &mut history, Some(&root.join("none.json")), "wrld_00000000-0000-4000-8000-0000000000bb"), None);
    let _ = std::fs::remove_dir_all(&root);
}

/// Batch 1129 H: Shared with me says plainly when nothing shared can reach this account: no VRChat account linked to
/// it, or one other than the VRChat account signed in here; nothing while it is not known.
#[test]
fn shared_with_me_says_when_shares_cannot_reach_this_account() {
    let inbox = |linked: Option<bool>, ids: &[&str]| controller_inbox::Status { linked, vrchat_user_ids: ids.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    assert_eq!(link_text(&inbox(None, &[]), Some(("usr_a", "Robin"))), None, "not read yet");
    assert!(link_text(&inbox(Some(false), &[]), None).unwrap().contains("No VRChat account is linked"));
    assert_eq!(link_text(&inbox(Some(true), &["usr_a"]), Some(("USR_A", "Robin"))), None, "the one signed in here");
    assert_eq!(link_text(&inbox(Some(true), &["usr_a"]), None), None, "nothing known here: nothing said");
    let other = link_text(&inbox(Some(true), &["usr_b"]), Some(("usr_a", "Robin"))).unwrap();
    assert!(other.contains("another VRChat account than Robin"), "{other}");
}

/// Batch 1129 H (review B3): something shared with the member while Shared with me shows (the tray's status names a newer
/// grant and its item) reads the first page and that item again; once landed, the item is in the list however old it
/// is, with every page already loaded and no next cursor; what shows stays meanwhile; a failed read is not taken as
/// shown and is tried again after a pause; Mine asks nothing.
#[test]
fn a_new_share_is_in_the_open_list_once_its_read_lands() {
    use orbiters_core::shares::{Item, Kind};
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    let item = |id: u64, taken: &str| Item { kind: Kind::Picture, id, taken_at: Some(taken.into()), created_at: taken.into(), ..Default::default() };
    // Thirty listed, every page loaded.
    let listed: Vec<Item> = (0..30).map(|n| item(100 + n, &format!("2026-11-{:02}T10:00:00Z", 28 - n % 27))).collect();
    let mut state = State { filter: Filter::Shared, asked: Some((Filter::Shared, String::new())), inbox_latest: Some(3), query_changed: -10.0, ..Default::default() };
    state.feed = Feed { items: listed.clone(), next: None };
    let step = |snap: &crate::state::Snapshot, state: &mut State| {
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        follow_lists(state, &ctx, &cx, Server::Development);
    };
    snap.shared_inbox.latest = 3;
    step(&snap, &mut state);
    assert!(!state.feed_job.running() && state.refreshing.is_none(), "nothing new: nothing asked");
    // A friend shares a picture taken a year before all thirty.
    snap.shared_inbox.latest = 5;
    snap.shared_inbox.latest_item = Some((Kind::Picture, 7));
    step(&snap, &mut state);
    assert!(state.feed_job.running() && state.refreshing == Some(5), "the first page and the item are read again");
    assert_eq!(state.feed.items.len(), 30, "what shows stays while it is read");
    assert_eq!(state.inbox_latest, Some(3), "not shown yet");
    state.feed_job = Job::default();
    // It fails: not taken as shown, and not asked again at once.
    land_feed(&mut state, Err(anyhow::anyhow!("Orbiters could not be reached")), 100.0);
    assert_eq!((state.inbox_latest, state.refreshing, state.error.as_deref()), (Some(3), None, None), "nothing changes on screen");
    assert_eq!(state.refresh_retry_at, 100.0 + REFRESH_RETRY);
    // (The context's clock is at 0: before the retry.)
    step(&snap, &mut state);
    assert!(!state.feed_job.running(), "not before its pause");
    state.refresh_retry_at = 0.0;
    step(&snap, &mut state);
    assert!(state.feed_job.running() && state.refreshing == Some(5), "after it, asked again");
    state.feed_job = Job::default();
    // It lands: the first 24 as Orbiters lists them, and the announced picture read on its own.
    let mut first = listed.clone();
    first.sort_by(|a, b| b.date().cmp(a.date()).then_with(|| b.id.cmp(&a.id)));
    let page = Feed { items: first[..24].to_vec(), next: Some("after-24".into()) };
    land_feed(&mut state, Ok((page, Announced::Found(item(7, "2025-11-01T10:00:00Z")))), 200.0);
    assert!(state.feed.items.iter().any(|i| i.id == 7), "the picture the notice speaks of is in the list");
    assert_eq!(state.feed.items.len(), 31);
    assert_eq!(state.feed.next, None, "every page still loaded");
    assert_eq!((state.inbox_latest, state.refreshing), (Some(5), None), "shown");
    step(&snap, &mut state);
    assert!(!state.feed_job.running(), "and not asked again");
    // Mine lists no shares: a change there asks nothing.
    let mut mine = State { filter: Filter::Mine, asked: Some((Filter::Mine, String::new())), inbox_latest: Some(5), query_changed: -10.0, ..Default::default() };
    snap.shared_inbox.latest = 6;
    step(&snap, &mut mine);
    assert!(!mine.feed_job.running());
}

/// Verification of round 1, C (the verifier's case): the first page reads again but the announced item's own read fails.
/// The grant is not taken as shown: what landed shows, and the item is read again after the pause until it is in the
/// list. Gone for good (404), it is not waited for.
#[test]
fn an_announced_item_that_could_not_be_read_is_read_again_until_it_is_in_the_list() {
    use orbiters_core::shares::{Item, Kind};
    let item = |id: u64, taken: &str| Item { kind: Kind::Picture, id, taken_at: Some(taken.into()), created_at: taken.into(), ..Default::default() };
    let listed: Vec<Item> = (0..30).map(|n| item(100 + n, &format!("2026-11-{:02}T10:00:00Z", 28 - n % 27))).collect();
    let mut state = State { filter: Filter::Shared, inbox_latest: Some(3), refreshing: Some(5), ..Default::default() };
    state.feed = Feed { items: listed.clone(), next: None };
    let mut first = listed.clone();
    first.sort_by(|a, b| b.date().cmp(a.date()).then_with(|| b.id.cmp(&a.id)));
    let page = Feed { items: first[..24].to_vec(), next: Some("after-24".into()) };
    land_feed(&mut state, Ok((page.clone(), Announced::Failed)), 100.0);
    assert_eq!(state.inbox_latest, Some(3), "the grant is not taken as shown");
    assert_eq!(state.refresh_retry_at, 100.0 + REFRESH_RETRY, "read again after the pause");
    assert_eq!(state.feed.items.len(), 30, "what landed shows");
    assert!(state.error.is_none());
    state.refreshing = Some(5);
    land_feed(&mut state, Ok((page.clone(), Announced::Found(item(7, "2025-11-01T10:00:00Z")))), 200.0);
    assert!(state.feed.items.iter().any(|i| i.id == 7));
    assert_eq!(state.inbox_latest, Some(5));
    // Taken back meanwhile: nothing to wait for.
    state.refreshing = Some(6);
    land_feed(&mut state, Ok((page, Announced::Gone)), 300.0);
    assert_eq!(state.inbox_latest, Some(6));
}

/// The same on a visit: the list asked afresh with an announced item that could not be read shows its first page, and the
/// grant stays to be shown (read again after the pause).
#[test]
fn a_visit_whose_announced_item_could_not_be_read_reads_it_again() {
    use orbiters_core::shares::{Item, Kind};
    let mut state = State { filter: Filter::Shared, fresh: Some(5), ..Default::default() };
    let page = Feed { items: vec![Item { kind: Kind::Capture, id: 4, ..Default::default() }], next: None };
    land_feed(&mut state, Ok((page.clone(), Announced::Failed)), 10.0);
    assert_eq!((state.inbox_latest, state.fresh, state.feed.items.len()), (None, None, 1));
    assert_eq!(state.refresh_retry_at, 10.0 + REFRESH_RETRY);
    let mut state = State { filter: Filter::Shared, fresh: Some(5), ..Default::default() };
    land_feed(&mut state, Ok((page, Announced::Found(Item { kind: Kind::Picture, id: 9, ..Default::default() }))), 10.0);
    assert_eq!((state.inbox_latest, state.feed.items.len()), (Some(5), 2));
}

/// Review H: everything taken back (or the VRChat account unlinked): the status names no grant; the list read again
/// keeps nothing of what was shared.
#[test]
fn what_was_taken_back_leaves_the_open_list() {
    use orbiters_core::shares::{Item, Kind};
    let mut state = State { filter: Filter::Shared, inbox_latest: Some(5), refreshing: Some(0), ..Default::default() };
    state.feed = Feed { items: vec![Item { kind: Kind::Capture, id: 4, ..Default::default() }], next: None };
    land_feed(&mut state, Ok((Feed::default(), Announced::None)), 0.0);
    assert!(state.feed.items.is_empty());
    assert_eq!(state.inbox_latest, Some(0));
}

/// The count on Shared with me.
#[test]
fn what_is_not_opened_is_counted_on_shared_with_me() {
    assert_eq!(unseen_badge(0), None);
    assert_eq!(unseen_badge(3).as_deref(), Some("3"));
    assert_eq!(unseen_badge(150).as_deref(), Some("99+"));
}
/// The list is made again when the watch saw, after the list was made, another revision than the one it was made
/// from; a look begun before the list says nothing of it. (The first look used to be taken as the list's own
/// state: a capture deleted between the list and that look stayed on the page.)
#[test]
fn a_list_is_out_of_date_when_a_later_look_saw_something_else() {
    let t = std::time::Instant::now();
    let later = t + std::time::Duration::from_secs(1);
    assert!(!list_is_stale(None, None));
    assert!(!list_is_stale(Some((t, 1)), None), "no list yet: it is being made");
    assert!(!list_is_stale(None, Some((t, 1))), "no look yet");
    assert!(!list_is_stale(Some((later, 1)), Some((t, 1))), "the same");
    assert!(list_is_stale(Some((later, 2)), Some((t, 1))), "changed since the list was made");
    assert!(!list_is_stale(Some((t, 2)), Some((later, 1))), "a look from before the list: the list is the newer");
}

/// The whole way from a change outside the app to the list on the page, with nothing of the member's read: the
/// captures, the visit history and the upload records are files of the test's. A capture's folder is deleted, the
/// history learns of an instance and an upload is recorded, all from outside, the pictures' index untouched and
/// the page not visited again: the page's list is made again by itself, without the deleted capture, the other
/// one filed under the instance it was taken in and marked as uploaded, and what the person had typed and where
/// they had scrolled is as it was.
#[test]
fn a_change_from_outside_reaches_the_list_on_the_page_without_a_visit() {
    use orbiters_core::contracts::manifest::{SessionManifest, WorldInfo, MANIFEST_FILE, MANIFEST_FORMAT};
    use orbiters_core::visited::{History, InstanceVisit};
    let root = std::env::temp_dir().join(format!("orbiters-gallery-delivery-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let captures = root.join("Sessions");
    let capture = |name: &str, created: &str| {
        let dir = captures.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let world = WorldInfo { id: Some("wrld_a".into()), name: Some("World A".into()), ..Default::default() };
        let manifest = SessionManifest { format: MANIFEST_FORMAT.into(), created_utc: created.into(), world: Some(world), ..Default::default() };
        std::fs::write(dir.join(MANIFEST_FILE), serde_json::to_vec(&manifest).unwrap()).unwrap();
        dir
    };
    let (one, two) = (capture("one", "2026-11-09T20:00:00Z"), capture("two", "2026-11-10T20:00:00Z"));
    let (history_file, records_file) = (root.join("visited-worlds.json"), root.join("capture-uploads.json"));
    let mut history = History::default();
    history.save(&history_file).unwrap();

    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    snap.settings.sessions_dir = captures.clone();
    let _alone = crate::worlds::news::alone();
    let pictures = crate::worlds::picture_revision();
    // With what the person did on the page: a search typed, the list scrolled.
    let mut state = State { sources: Some((history_file.clone(), Some(records_file.clone()))), query: "world".into(), scroll_offset: 240.0, ..Default::default() };
    state.folders.set_sources(history_file.clone(), Some(records_file.clone()));
    let mut time = 0.0;
    let mut frame = |state: &mut State| {
        time += 1.0 / 60.0;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut output = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
            let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            follow_locals(state, ui, &cx, Server::Production);
        });
        output.textures_delta.clear();
    };
    // Frames as they are asked for, until the list is as `done` wants it.
    let mut until = |state: &mut State, what: &str, done: &dyn Fn(&State) -> bool| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            frame(state);
            if done(state) {
                return;
            }
            assert!(std::time::Instant::now() < limit, "{what}: {} entries", state.locals.len());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let is = |entry: &Entry, dir: &std::path::Path| matches!(&entry.local, Some(controller::Local::Session(d)) if d == dir);

    until(&mut state, "the first list", &|s| s.locals.len() == 2 && s.folders.local_seen().is_some());
    assert!(state.locals.iter().any(|e| is(e, &one)) && state.locals.iter().any(|e| is(e, &two)));
    assert!(state.locals.iter().all(|e| e.instance.is_none() && e.remote.is_none()), "no instance known, nothing uploaded");
    let made = state.listed;

    // From outside: a capture's folder goes, the history learns where the other was taken, its upload is recorded.
    std::fs::remove_dir_all(&one).unwrap();
    history.instances.push(InstanceVisit { world_id: "wrld_a".into(), instance: "77~private".into(), at: controller::unix("2026-11-10T19:30:00Z") });
    history.save(&history_file).unwrap();
    let item = orbiters_core::shares::Item { kind: orbiters_core::shares::Kind::Capture, id: 9, mine: true, ..Default::default() };
    controller::write_record_for_test(&records_file, &two, item);
    state.folders.look_now();

    until(&mut state, "the list made again", &|s| s.listed != made && !s.local_job.running());
    assert_eq!(state.locals.len(), 1, "the deleted capture is gone from the page");
    let left = &state.locals[0];
    assert!(is(left, &two));
    assert_eq!(left.instance.as_deref(), Some("77~private"), "filed under the instance the history learned of");
    assert_eq!(left.remote.as_ref().map(|item| item.id), Some(9), "and marked as uploaded");
    // Nothing the person did was touched, the pictures' index did not change, and no visit was needed.
    assert_eq!((state.query.as_str(), state.scroll_offset), ("world", 240.0));
    assert_eq!(crate::worlds::picture_revision(), pictures);
    // And it rests: the look that follows sees what the list was made from.
    let settled = state.listed;
    state.folders.look_now();
    std::thread::sleep(std::time::Duration::from_millis(150));
    for _ in 0..5 {
        frame(&mut state);
    }
    assert!(state.listed == settled && !state.local_job.running(), "made once, not again and again");
    std::fs::remove_dir_all(&root).ok();
}

/// Night PAGES-UI-23: while Orbiters cannot be reached the account's check comes and goes every minute (Offline,
/// Checking, Offline): the same person, so the decoded pictures stay and the list is not made again. Orbiters
/// answering again asks the feed again; another name is another account and starts over.
#[test]
fn the_account_check_coming_and_going_is_not_another_account() {
    use crate::state::AccountState as A;
    let root = std::env::temp_dir().join(format!("orbiters-gallery-account-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("Sessions")).unwrap();
    let history_file = root.join("visited-worlds.json");
    orbiters_core::visited::History::default().save(&history_file).unwrap();
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    snap.settings.sessions_dir = root.join("Sessions");
    let mut state = State { sources: Some((history_file.clone(), None)), ..Default::default() };
    state.folders.set_sources(history_file, None);
    let mut time = 0.0;
    let mut frame = |state: &mut State, account: A| {
        // (The member's key, as the service gives it with them.)
        snap.account.member = account.username().map(|u| format!("production/{u}"));
        snap.account.state = account;
        time += 1.0 / 60.0;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut output = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
            let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            follow_locals(state, ui, &cx, Server::Production);
        });
        output.textures_delta.clear();
    };
    let offline = || A::Offline { username: Some("x".into()) };
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while state.listed.is_none() || state.local_job.running() {
        frame(&mut state, offline());
        assert!(std::time::Instant::now() < limit, "the first list");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    state.pictures = Some(crate::worlds::Pictures::new(&ctx));
    state.asked = Some((Filter::All, String::new()));
    let listed = state.listed;
    for account in [A::Checking { username: Some("x".into()) }, offline(), A::Checking { username: Some("x".into()) }, offline()] {
        frame(&mut state, account);
        assert!(!state.local_job.running(), "the list is not made again");
        assert!(state.pictures.is_some(), "the decoded pictures stay");
        assert!(state.asked.is_some(), "nothing new to ask while Orbiters cannot be reached");
    }
    assert_eq!(state.listed, listed);
    frame(&mut state, A::SignedIn { username: "x".into() });
    assert!(state.pictures.is_some() && !state.local_job.running(), "Orbiters answering is not another account");
    assert!(state.asked.is_none(), "but the feed is asked again");
    state.asked = Some((Filter::All, String::new()));
    frame(&mut state, A::Checking { username: Some("x".into()) });
    frame(&mut state, A::SignedIn { username: "x".into() });
    assert!(state.asked.is_some(), "a check that confirms the sign-in asks nothing again");
    frame(&mut state, A::SignedIn { username: "y".into() });
    assert!(state.pictures.is_none(), "another account starts over");
    std::fs::remove_dir_all(&root).ok();
}

/// Night3, verifier point 7 (updated for batch 1215's card size slider, `SIZER_W + 8.0 = 144` points beside the
/// layout picker): the row stacks only when a filter's words would reach the size slider / layout picker, not when
/// the two tracks only touch. English at 1073 points of head (`929 + 144`; filters 420, Requests 113) stays on one
/// row while the tracks touch without words overlapping; Portuguese there (filters 457) stacks.
#[test]
fn the_filters_row_stacks_only_when_words_would_reach_the_picker() {
    let slider = arrangement::SIZER_W + 8.0;
    assert!(!row_stacks(929.0 + slider, 420.0, 113.0), "English: the tracks touch, no words overlap");
    assert!(row_stacks(929.0 + slider, 457.0, 113.0), "Portuguese: its last filter would run under the sizer/picker");
    assert!(!row_stacks(984.0 + slider, 457.0, 113.0), "Portuguese wider: room for all");
    assert!(row_stacks(929.0, 420.0, 113.0), "at 929 points with the size slider, English now stacks cleanly instead of overlapping");
    assert!(row_stacks(919.0, 200.0, 113.0), "under 920 points of head, always two rows");
}

/// Verifier (night3, point 1): another account, or the same one whose sign-in was refused, takes everything of the
/// old one off the screen at once, while this computer's folders are still being read: its feed, the decoded
/// pictures, an editor of one of its pictures. (They stayed until the scan ended.) An editor of a picture of this
/// computer stays.
#[test]
fn another_account_takes_the_old_ones_pictures_away_at_once_even_during_a_scan() {
    use crate::state::AccountState as A;
    use super::super::editor::{files::{Remote, RemoteKind}, Editor, Source};
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    let root = std::env::temp_dir().join(format!("orbiters-gallery-forget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("Sessions")).unwrap();
    let history_file = root.join("visited-worlds.json");
    orbiters_core::visited::History::default().save(&history_file).unwrap();
    snap.settings.sessions_dir = root.join("Sessions");
    let mut state = State { fixture: true, sources: Some((history_file, None)), ..Default::default() };
    let mut frame = |state: &mut State, account: A| {
        // (The member's key, as the service gives it with them.)
        snap.account.member = account.username().map(|u| format!("production/{u}"));
        snap.account.state = account;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            follow_locals(state, ui, &cx, Server::Production);
        });
        output.textures_delta.clear();
    };
    let signed_in = |name: &str| A::SignedIn { username: name.into() };
    let remote_editor = || Editor::open(&ctx, Source::remote(Remote { kind: RemoteKind::Gallery, id: 12, ..Default::default() }), "World");
    for change in [signed_in("y"), A::Expired { username: Some("x".into()) }] {
        frame(&mut state, signed_in("x"));
        // A scan of this computer's folders that does not end, made for x: it read x's upload records (an entry
        // shared by x, `x_key`).
        let (hold, held) = std::sync::mpsc::channel::<()>();
        let x = state.account.owner().cloned().expect("x seen");
        let x_entry = controller::remote_entry(orbiters_core::shares::Item { kind: orbiters_core::shares::Kind::Picture, id: 77, mine: true, ..Default::default() });
        let x_key = x_entry.key.clone();
        state.local_job = Job::spawn(&ctx, move || {
            let _ = held.recv();
            super::super::ForAccount::new(&x, (std::time::Instant::now(), 0, vec![x_entry]))
        });
        // What x has on screen: a page of its feed, decoded pictures, the editor of one of its pictures.
        state.feed = Feed { items: vec![orbiters_core::shares::Item::default()], ..Default::default() };
        state.pictures = Some(crate::worlds::Pictures::new(&ctx));
        state.editor = Some(remote_editor());
        // And a picture of x carried out of its window, its file arriving (verify2: it stayed, and could still be
        // handed to Windows while the button was down).
        let carried = controller::remote_entry(orbiters_core::shares::Item { kind: orbiters_core::shares::Kind::Picture, id: 78, ..Default::default() });
        state.select.stage_carried(&carried, root.join("x-picture.png"));
        frame(&mut state, change.clone());
        assert!(!state.select.keeps_anything(), "{change:?}: nothing of x's to drag, copy or fetch");
        assert!(state.local_job.running(), "the scan is still running");
        assert!(state.feed.items.is_empty(), "{change:?}: the old account's feed goes at once");
        assert!(state.pictures.is_none(), "{change:?}: and its decoded pictures");
        assert!(state.editor.is_none(), "{change:?}: and the editor of one of its pictures");
        // Night4, verify2: x's scan ends after the change: its list is never taken in (it was, wholesale, with x's
        // sharing and associations); it is made again for who is signed in now.
        drop(hold);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            frame(&mut state, change.clone());
            assert!(!state.locals.iter().any(|e| e.key == x_key), "{change:?}: x's list landed after the change");
            if !state.local_job.running() {
                break;
            }
            assert!(std::time::Instant::now() < until, "the scans never ended");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(state.listed.is_some(), "{change:?}: the list was made again");
    }
    // An editor of a picture of this computer is the person's own work: it stays.
    frame(&mut state, signed_in("x"));
    let path = orbiters_core::paths::stand_ins().join("local-edit.png");
    state.editor = Some(Editor::open(&ctx, Source::picture(&path), "World"));
    frame(&mut state, signed_in("z"));
    assert!(state.editor.is_some());
    std::fs::remove_dir_all(&root).ok();
}

/// Copy public link on the card of a capture edited since it was shared never copies the link of the version shared
/// before: its window opens, updates it and copies the link once that is done (as its own Copy public link does). An
/// unedited capture's link is copied at once, without a window.
#[test]
fn copy_public_link_on_an_edited_shared_capture_updates_it_first() {
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let snap = ctl.view();
    let mut e = controller::remote_entry(orbiters_core::shares::Item {
        kind: orbiters_core::shares::Kind::Capture,
        id: 3,
        mine: true,
        public: true,
        can_share: true,
        ..Default::default()
    });
    e.world_id = "wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd".into();
    e.local = Some(controller::Local::Session(std::path::PathBuf::from("C:/Sessions/Far Planets 2026-11-02 14-30-00")));
    e.ready = true;
    e.edits = Some(Ok("0f3a9c2be1d47a60-5b1e0c9d2a7f3e18".into()));
    e.uploaded_edits = Some(orbiters_reconstruct::edit::UNEDITED.into());
    let copy_link = |e: &Entry| {
        let mut state = State::default();
        let (mut clicked, mut community, mut asset, mut instance) = (None, None, None, None);
        let mut opened = Opened { clicked: &mut clicked, community: &mut community, asset: &mut asset, instance: &mut instance };
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        act_menu(&ctx, &mut cx, &mut state, &[], e.clone(), Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 120.0)), Menu::CopyLink, &mut opened);
        state.dialog.as_ref().and_then(|d| d.asked().map(|(operation, copy)| (matches!(operation, controller::Operation::Update), copy)))
    };
    assert!(e.edited_since_upload());
    assert_eq!(copy_link(&e), Some((true, true)), "its window updates it, then copies the link");
    e.uploaded_edits = e.edits.clone().and_then(Result::ok);
    assert_eq!(copy_link(&e), None, "as shared: the link is copied at once");
}

/// DPG-29: under the splash, before the page is drawn once, its list is read (it was asked for when the splash ended,
/// 1.9 s after the window opened).
#[test]
fn the_list_is_read_before_the_page_shows() {
    let temp = crate::link_smoke::Scratch::new("orbiters-gallery-prepare", false).unwrap();
    let root = &temp.path;
    std::fs::create_dir_all(root.join("Sessions")).unwrap();
    let history = root.join("visited-worlds.json");
    orbiters_core::visited::History::default().save(&history).unwrap();
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    snap.settings.sessions_dir = root.join("Sessions");
    // (Nothing is asked of Orbiters here.)
    let mut state = State { sources: Some((history.clone(), None)), filter: Filter::Mine, asked: Some((Filter::Mine, String::new())), ..Default::default() };
    state.folders.set_sources(history, None);
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0.0;
    let mut frames = 0;
    while state.listed.is_none() {
        time += 1.0 / 60.0;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut output = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
            let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            prepare(ui, &cx, &mut state);
        });
        output.textures_delta.clear();
        frames += 1;
        assert!(frames > 1 || state.local_job.running() || state.listed.is_some(), "asked at the first frame");
        assert!(std::time::Instant::now() < limit, "the list");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // The page's own first frame asks for nothing more.
    assert!(!state.local_job.running() && !state.local_dirty);
}

/// The page over `n` pictures of this computer, ten to an instance, at rest: what a frame allocates, and how many times the
/// list was laid out over those frames.
#[cfg(test)]
fn frames_over(n: usize, layout: GalleryLayout, remote: bool) -> (u64, u64) {
    let temp = crate::link_smoke::Scratch::new("orbiters-gallery-frames", false).unwrap();
    let root = &temp.path;
    std::fs::create_dir_all(root.join("Sessions")).unwrap();
    let history = root.join("visited-worlds.json");
    orbiters_core::visited::History::default().save(&history).unwrap();
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl =
        std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut snap = (*ctl.view()).clone();
    snap.settings.sessions_dir = root.join("Sessions");
    let mut state = State { sources: Some((history.clone(), None)), filter: Filter::Mine, asked: Some((Filter::Mine, String::new())), ..Default::default() };
    state.folders.set_sources(history, None);
    state.layout = layout;
    state.layout_saved = Some(snap.settings.photos_layout);
    state.locals = (0..n)
        .map(|i| {
            let mut e = controller::remote_entry(orbiters_core::shares::Item::default());
            e.key = format!("C:/Pictures/VRChat/picture-{i:06}.png");
            e.remote = remote.then(|| Box::new(orbiters_core::shares::Item { kind: orbiters_core::shares::Kind::Picture, id: 1 + i as u64, ..Default::default() }));
            e.local = (!remote).then(|| controller::Local::Picture(e.key.clone().into()));
            e.world_id = format!("wrld_{}", i / 10);
            e.world_name = format!("World {}", i / 10);
            e.instance = Some(format!("{}~friends(usr_x)", i / 10));
            e.taken = 1_790_000_000 - i as u64 * 60;
            e.size = Some([1600 + 100 * (i as u32 % 5), 900]);
            e
        })
        .collect();
    // The list is not read again while this one is looked at.
    let (hold, held) = std::sync::mpsc::channel::<()>();
    state.local_job = Job::spawn(&ctx, move || {
        let _ = held.recv();
        super::super::ForAccount::new(&Default::default(), (std::time::Instant::now(), 0, Vec::new()))
    });
    let (mut capture, mut projects) = (super::super::capture::State::default(), super::super::projects::State::default());
    let mut time = 0.0;
    let mut frame = |state: &mut State, step: f64| {
        time += step;
        let input = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0))), ..Default::default() };
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            show(ui, &mut cx, state, &mut capture, &mut projects);
        });
        output.textures_delta.clear();
    };
    // Four seconds, for what comes in to have come in; then frames at rest.
    for _ in 0..60 {
        frame(&mut state, 1.0 / 15.0);
    }
    assert_eq!(state.shown.len(), n);
    let made = state.places_made;
    let allocated = crate::test_alloc::count(|| (0..30).for_each(|_| frame(&mut state, 1.0 / 60.0)));
    let made = state.places_made - made;
    // The same pictures drawn in both, so what a frame costs can be compared.
    assert!(state.cards.len() < 60, "{} cards drawn", state.cards.len());
    drop(hold);
    (allocated / 30, made)
}

/// DPG-3: a frame of the gallery costs what is in view, whatever the library. It laid every group out twice, made a
/// map of every picture's key, and drew every group's heading, at every frame.
#[test]
fn a_frame_costs_what_is_in_view_whatever_the_library() {
    for layout in [GalleryLayout::Rows, GalleryLayout::Masonry, GalleryLayout::Grid] {
        let (small, _) = frames_over(200, layout, false);
        let (large, made) = frames_over(5000, layout, false);
        assert_eq!(made, 0, "{layout:?}: nothing changed, nothing laid out again");
        assert!(large <= small + small / 5 + 40, "{layout:?}: {large} allocations a frame over 5000 pictures, {small} over 200");
    }
}

#[test]
fn a_frame_of_remote_gallery_uses_published_settings() {
    let (allocations, layouts) = frames_over(200, GalleryLayout::Grid, true);
    assert!(allocations < 5_000, "{allocations} allocations a frame for eight visible Orbiters-only cards");
    assert_eq!(layouts, 0);
}

/// What every group laid out one after the other gave, as egui stacked them (DPG-3: the list's places are made once
/// and looked up), and what is looked up in them is what a walk over everything finds.
#[test]
fn the_places_of_the_list_are_those_egui_stacked() {
    for layout in [GalleryLayout::Rows, GalleryLayout::Masonry, GalleryLayout::Grid] {
        let groups = vec![0..3, 3..4, 4..40, 40..41, 41..90];
        let aspect = |i: usize| [1.78f32, 0.5625, 1.0, 1.333, 2.2][i % 5];
        let head = |first: usize| if first == 4 { 116.0 } else { 52.0 };
        let (width, spacing) = (1013.37f32, 3.0f32);
        let key = arrangement::Key { entries: 1, aspects: 1, layout, width, spacing, size: 1.0 };
        let places = arrangement::Places::make(key, 1, &groups, head, aspect, CARD_MIN, CARD_BODY);
        let ctx = egui::Context::default();
        let (mut heads, mut cells, mut bottom, mut base) = (Vec::new(), Vec::new(), 0.0, egui::Pos2::ZERO);
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0))), ..Default::default() }, |ui| {
            (heads, cells) = (Vec::new(), Vec::new());
            ui.spacing_mut().item_spacing.y = spacing;
            ui.add_space(17.3);
            base = ui.cursor().min.round_ui();
            for g in &groups {
                heads.push(ui.allocate_exact_size(vec2(width, head(g.start)), Sense::hover()).0);
                ui.add_space(12.0);
                let aspects: Vec<f32> = g.clone().map(aspect).collect();
                let (rects, height) = arrangement::arrange(layout, &aspects, width, CARD_MIN, CARD_BODY);
                let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                cells.extend(rects.into_iter().map(|r| r.translate(area.min.to_vec2())));
                ui.add_space(32.0);
            }
            bottom = ui.cursor().top();
        });
        output.textures_delta.clear();
        let same = |a: Rect, b: Rect| a.min.distance(b.min) < 0.002 && a.max.distance(b.max) < 0.002;
        for (g, was) in places.groups.iter().zip(&heads) {
            let is = g.heading(width).translate(base.to_vec2());
            assert!(same(is, *was), "{layout:?}: {is:?}, {was:?}");
        }
        for (is, was) in places.cells.iter().zip(&cells) {
            let is = is.translate(base.to_vec2());
            assert!(same(is, *was), "{layout:?}: {is:?}, {was:?}");
        }
        assert!((base.y + places.height - bottom).abs() < 0.05, "{layout:?}");
        let keys: Vec<String> = (0..90).map(|i| format!("k{}", (i * 37) % 90)).collect();
        for step in 0..200 {
            let from = step as f32 * places.height / 190.0 - 100.0;
            let to = from + 700.0;
            let shows = |r: &Rect| r.bottom() >= from && r.top() <= to;
            let mut found = Vec::new();
            for g in places.groups_within(from, to) {
                found.extend(places.cells_within(g, from, to).filter(|i| shows(&places.cells[*i])));
            }
            assert_eq!(found, (0..90).filter(|i| shows(&places.cells[*i])).collect::<Vec<_>>(), "{layout:?} from {from}");
            let headings = places.groups.iter().filter(|g| shows(&g.heading(width))).count();
            assert_eq!(places.groups_within(from, to).iter().filter(|g| shows(&g.heading(width))).count(), headings, "{layout:?} from {from}");
            let topmost = (0..90).filter(|i| places.cells[*i].top() >= from).min_by(|a, b| places.cells[*a].top().total_cmp(&places.cells[*b].top()).then_with(|| keys[*a].cmp(&keys[*b])));
            assert_eq!(places.topmost(from, |i| &keys[i]).map(|t| t.0), topmost, "{layout:?} from {from}");
        }
    }
}

#[test]
fn progressive_layout_keeps_the_visible_picture_at_the_same_screen_position() {
    let (before, after) = (900.0, 1240.0);
    let offset = anchored_scroll_offset(850.0, Some(after - before)).unwrap();
    assert_eq!(after - offset, before - 850.0);
    assert!(anchored_scroll_offset(0.0, Some(after - before)).is_none());
    assert!(anchored_scroll_offset(850.0, Some(0.0)).is_none());
    assert!(anchored_scroll_offset(850.0, None).is_none(), "removed, or nothing laid out again");
}

#[test]
fn scan_batches_do_not_retry_the_remote_feed_or_clear_its_error() {
    let mut state = State::default();
    let mut key = (0, 1, std::path::PathBuf::from("captures"), false, "signed-in".into(), 0);
    state.observe_context(key.clone());
    state.asked = Some((Filter::All, String::new()));
    state.error = Some("Too many attempts".into());
    for batch in 1..100 {
        state.local_dirty = true;
        key.0 = batch;
        key.5 = batch;
        state.observe_context(key.clone());
        assert!(state.asked.is_some(), "local discoveries must not cause a remote request");
        assert!(state.error.is_some(), "a scan must not retry a rate limited feed");
    }
    key.4 = "other-account".into();
    state.observe_context(key);
    assert!(state.asked.is_none(), "a different account needs its own feed");
}

#[test]
fn instance_groups_cross_midnight_but_never_worlds_or_unknown_days() {
    let entry = |world: &str, instance: Option<&str>, taken| {
        let mut e = controller::remote_entry(orbiters_core::shares::Item::default());
        e.world_id = world.into();
        e.instance = instance.map(str::to_owned);
        e.taken = taken;
        e
    };
    let entries = vec![
        entry("a", Some("one"), 172805),
        entry("a", Some("one"), 172799),
        entry("a", Some("two"), 172798),
        entry("b", Some("one"), 172797),
        entry("a", None, 172796),
        entry("a", None, 86399),
    ];
    assert_eq!(groups(&entries, |_| false), vec![0..2, 2..3, 3..4, 4..5, 5..6]);
    assert_eq!(groups(&entries, |e| e.world_id == "a" && e.instance.is_none()), vec![0..2, 2..3, 3..4, 4..6]);
}
#[test]
fn instances_read_as_number_kind_and_region() {
    assert_eq!(instance_parts("12345~friends(usr_1)~region(eu)"), ("12345", "Friends", "eu"));
    assert_eq!(instance_parts("777~private(usr_1)~canRequestInvite~region(jp)"), ("777", "Invite+", "jp"));
    assert_eq!(instance_parts("42"), ("42", "Public", ""));
}

#[test]
fn card_menu_delete_requires_fresh_press_confirmation_and_supports_cancel() {
    use egui::{Event, Modifiers, PointerButton, RawInput};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(
        crate::controller::Controller::new(orbiters_core::settings::Settings::default()),
    ));
    let snap = (*ctl.view()).clone();
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let path = std::path::PathBuf::from("C:/temp/2026-12-09 Test Clip.mp4");
    let mut entry = controller::remote_entry(orbiters_core::shares::Item::default());
    entry.remote = None;
    entry.key = path.to_string_lossy().into();
    entry.local = Some(controller::Local::Video { path, duration_s: 12.0, notes: String::new(), favorite: false });

    let mut state = State::default();
    state.deleter = Some(std::sync::Arc::new(move |_| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));

    let mut time = 0.0;
    let mut run_frame = |state: &mut State, events: Vec<Event>| {
        time += 1.0 / 60.0;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))), time: Some(time), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            show_delete_confirm(ui.ctx(), &mut cx, state);
        });
        out.textures_delta.clear();
    };
    let button = |at: egui::Pos2, pressed: bool| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
    // Delete in the card's menu.
    let choose_delete = |state: &mut State| {
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        let (mut clicked, mut community, mut asset, mut instance) = (None, None, None, None);
        let mut opened = Opened { clicked: &mut clicked, community: &mut community, asset: &mut asset, instance: &mut instance };
        act_menu(&ctx, &mut cx, state, std::slice::from_ref(&entry), entry.clone(), Rect::NOTHING, Menu::Delete, &mut opened);
    };

    // 1. Triggering Delete from the card menu opens confirmation and does NOT call recycler.
    choose_delete(&mut state);
    assert!(state.delete_confirm.is_some(), "Delete from card menu must open confirmation");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "must not call recycler before confirmation");

    // Render confirmation to lay out Cancel and Delete buttons.
    run_frame(&mut state, vec![]);
    let confirm_pos = state.delete_confirm.as_ref().unwrap().confirm_rect.unwrap().center();
    let cancel_pos = state.delete_confirm.as_ref().unwrap().cancel_rect.unwrap().center();

    // 2. Releasing an already-held pointer over Confirm (simulating the menu click release) must NOT confirm.
    run_frame(&mut state, button(confirm_pos, false));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "stale release must not confirm deletion");
    assert!(state.delete_confirm.is_some());

    // 3. Pressing Cancel dismisses confirmation with 0 recycler calls.
    run_frame(&mut state, button(cancel_pos, true));
    run_frame(&mut state, button(cancel_pos, false));
    assert!(state.delete_confirm.is_none(), "Cancel must close confirmation");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "Cancel must never invoke recycler");

    // 4. Open Delete confirmation again, then confirm on a fresh separate press + release -> 1 recycler call.
    choose_delete(&mut state);
    run_frame(&mut state, vec![]);
    let confirm_pos = state.delete_confirm.as_ref().unwrap().confirm_rect.unwrap().center();
    run_frame(&mut state, button(confirm_pos, true));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "press down alone must not delete yet");
    run_frame(&mut state, button(confirm_pos, false));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "fresh press + release on Confirm must call recycler once");
    assert!(state.delete_confirm.is_none());
    assert!(state.local_dirty);
}

/// Delete takes the card's own, or the selection it is in: a picture with its layers, a capture as a folder. What is only on Orbiters or
/// is another computer's is left out.
#[test]
fn delete_takes_what_is_this_computers_and_all_of_it() {
    let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
    let snap = (*ctl.view()).clone();
    let made = |key: &str, local: Option<controller::Local>| {
        let mut e = controller::remote_entry(orbiters_core::shares::Item::default());
        (e.key, e.local, e.remote) = (key.into(), local, None);
        e
    };
    let picture = |p: &str| Some(controller::Local::Picture(p.into()));
    let mut layered = made("layered", picture("C:/a/VRChat_one.png"));
    let layer = |p: &str| controller::Layer { path: p.into(), name: "Player".into(), width: 1920, height: 1080, shared: None };
    layered.layers = vec![layer("C:/a/VRChat_one.png"), layer("C:/a/VRChat_one_Player.png")];
    let mut shared = made("capture", Some(controller::Local::Session("C:/s/one".into())));
    let mine = |id| Some(Box::new(orbiters_core::shares::Item { mine: true, id, ..Default::default() }));
    shared.remote = mine(1);
    shared.world_name = "Paper Theater".into();
    let mut away = made("only-orbiters", None);
    away.remote = mine(2);
    let mut friends = made("a-friend-s", None);
    friends.remote = Some(Box::default());
    let theirs = made("device:abc:1", picture("C:/cache/x.png"));
    let entries = [layered, shared, away, theirs, friends];
    let mut select = crate::pages::gallery_select::Selection::default();
    let one = to_delete(&entries, &select, &entries[0], &snap).unwrap();
    assert_eq!((one.name.as_str(), one.online.len(), one.items.len()), ("VRChat_one", 0, 1));
    assert_eq!(one.items[0].1, vec![std::path::PathBuf::from("C:/a/VRChat_one_Player.png")]);
    let one = to_delete(&entries, &select, &entries[1], &snap).unwrap();
    assert_eq!((one.name.as_str(), one.online.len(), one.also), ("Paper Theater", 1, false));
    let one = to_delete(&entries, &select, &entries[2], &snap).unwrap();
    assert_eq!((one.items.len(), one.online.len(), one.also), (0, 1, true), "only on Orbiters: that is what is deleted");
    assert!([3, 4].iter().all(|i| to_delete(&entries, &select, &entries[*i], &snap).is_none()));
    entries.iter().for_each(|e| select.toggle(&e.key));
    let all = to_delete(&entries, &select, &entries[0], &snap).unwrap();
    assert_eq!((all.items.len(), all.online.len(), all.also), (2, 2, false));
}

#[test]
fn video_play_badge_is_exact_center_of_visible_picture_rect_at_every_size_and_aspect() {
    let cases = [
        // Wide landscape tile (16:9)
        (Rect::from_min_size(pos2(47.0, 98.0), vec2(373.0, 210.0)), 18.0),
        // Ultrawide panorama tile
        (Rect::from_min_size(pos2(12.0, 40.0), vec2(600.0, 140.0)), 18.0),
        // Tall portrait tile (9:16)
        (Rect::from_min_size(pos2(120.0, 30.0), vec2(150.0, 266.0)), 18.0),
        // Square tile
        (Rect::from_min_size(pos2(20.0, 20.0), vec2(220.0, 220.0)), 18.0),
        // Grid card picture area (16:9 above body)
        (Rect::from_min_size(pos2(32.0, 120.0), vec2(270.0, 270.0 * 9.0 / 16.0)), 22.0),
        // Small narrow tile (badge clamps cleanly inside)
        (Rect::from_min_size(pos2(0.0, 0.0), vec2(48.0, 48.0)), 22.0),
    ];
    for (thumb, preferred_r) in cases {
        let badge = video_play_badge(thumb, preferred_r);
        assert!(
            (badge.rect.center().x - thumb.center().x).abs() < 1e-4
                && (badge.rect.center().y - thumb.center().y).abs() < 1e-4,
            "badge center {:?} must match thumb center {:?} for thumb {:?}",
            badge.rect.center(),
            thumb.center(),
            thumb
        );
        assert!(thumb.contains_rect(badge.rect), "badge {:?} must stay within thumb {:?}", badge.rect, thumb);
        let [tl, bl, tip] = badge.triangle;
        // Exact vertical symmetry around the circle center.
        assert!(((tl.y + bl.y) * 0.5 - badge.rect.center().y).abs() < 1e-4);
        assert!((tip.y - badge.rect.center().y).abs() < 1e-4);
        // Optically centered horizontally: right of geometric center, centroid slightly left, all vertices inside circle.
        let geom_cx = (tl.x + tip.x) * 0.5;
        assert!(geom_cx > badge.rect.center().x, "play triangle geometric center should sit slightly right for optical balance");
        assert!(geom_cx - badge.rect.center().x < badge.radius * 0.12, "optical shift must stay subtle");
        for v in badge.triangle {
            assert!(v.distance(badge.rect.center()) < badge.radius * 0.7, "triangle vertex must sit well inside circle");
        }
    }
}

/// A gallery of made-up videos, enough for it to scroll, and the pages it is drawn with.
struct Tall {
    ctx: egui::Context,
    ctl: crate::backend::Ctl,
    capture: super::super::capture::State,
    projects: super::super::projects::State,
    time: f64,
}

impl Tall {
    fn new() -> (Self, State) {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let ctl: crate::backend::Ctl =
            std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let mut state = State::default();
        state.stage(&ctx, "gallery-video-tiles");
        state.layout = GalleryLayout::Rows;
        // Enough entries so the gallery can scroll before opening a video.
        let mut entries = Vec::new();
        for i in 0..16 {
            let key = format!("fixture-video-{i}.mp4");
            entries.push(Entry {
                key,
                world_id: format!("wrld_00000000-0000-4000-8000-{i:012}"),
                world_name: format!("World {i}"), // i18n: not shown (a test)
                taken: 1_765_300_000 - i as u64 * 1000,
                instance: Some(format!("{i}000~hidden(usr_test)~region(eu)")),
                source_key: None,
                people: vec![],
                local: Some(controller::Local::Video {
                    path: std::path::PathBuf::from(format!("nonexistent-test-{i}.mp4")),
                    duration_s: 12.0,
                    notes: String::new(),
                    favorite: false,
                }),
                remote: None,
                content: Default::default(),
                ready: true,
                no_keyframes: false,
                picture_mode: None,
                no_depth: false,
                trimmed: false,
                result: None,
                improved: false,
                picture: None,
                size: Some([1920, 1080]),
                layers: Vec::new(),
                edits: None,
                uploaded_edits: None,
            });
        }
        // Staged twice, as the scenes do (their first frame, and once the page's own list landed).
        state.stage_extra(entries.clone());
        state.stage_extra(entries);
        let keys: std::collections::HashSet<&str> = state.locals.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys.len(), state.locals.len(), "each picture is listed once: two cards with one key share a widget id");
        state.stage_made_up_only();
        (Self { ctx, ctl, capture: Default::default(), projects: Default::default(), time: 0.0 }, state)
    }

    fn frame(&mut self, state: &mut State, events: Vec<egui::Event>) {
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 720.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let snap = self.ctl.view();
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| {
                let mut cx = Cx { ctl: &self.ctl, snap: &snap, toasts: &mut toasts, entered: -5.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
                show(ui, &mut cx, state, &mut self.capture, &mut self.projects);
            });
        });
        out.textures_delta.clear();
    }

    fn frames(&mut self, state: &mut State, n: usize) {
        for _ in 0..n {
            self.frame(state, Vec::new());
        }
    }

    fn wheel(&mut self, state: &mut State, by: f32) {
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, by), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
        self.frame(state, vec![egui::Event::PointerMoved(pos2(400.0, 400.0)), wheel]);
        self.frames(state, 12);
    }
}

/// The note under the list goes by itself (the feed is asked again) while the page is scrolled to its end: every card stays where it is on the
/// screen, so that a press meant for one lands on it, and the room the note had goes once scrolled up.
#[test]
fn a_note_under_the_cards_going_moves_none_of_them() {
    let (mut g, mut state) = Tall::new();
    state.error = Some("Sign in first".into());
    g.frames(&mut state, 8);
    g.wheel(&mut state, -100_000.0);
    // (The places of the cards drawn now: those scrolled out of view are remembered too.)
    state.cards.clear();
    g.frame(&mut state, Vec::new());
    let (end, cards) = (state.scroll_offset, state.cards.clone());
    let (key, at) = cards.iter().find(|(_, r)| r.top() >= 180.0 && r.bottom() <= 680.0).map(|(k, r)| (k.clone(), r.center())).expect("a card in view");
    for error in [None, Some("Sign in first".to_string()), None] {
        state.error = error;
        state.cards.clear();
        g.frames(&mut state, 6);
        assert!((state.scroll_offset - end).abs() < 0.5, "at {} of {end}", state.scroll_offset);
        assert!((state.cards[&key].center() - at).length() < 0.5, "{:?} was at {at:?}", state.cards[&key]);
    }
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    g.frame(&mut state, vec![egui::Event::PointerMoved(at), button(true)]);
    g.frame(&mut state, vec![button(false)]);
    assert_eq!(state.video_viewer.as_ref().map(|v| v.entry.key.clone()), Some(key), "the card under the pointer opens");
    state.video_viewer = None;
    g.frames(&mut state, 2);
    // Scrolled up and to the end again: the page ends under its last card, nothing left of the note.
    g.wheel(&mut state, 400.0);
    g.wheel(&mut state, -100_000.0);
    assert!(state.scroll_offset < end - 40.0, "ends at {}, with the note at {end}", state.scroll_offset);
    // At the top nothing is held.
    assert_eq!((held_under(0.0, 300.0, 80.0), held_under(50.0, -10.0, 80.0), held_under(50.0, 30.0, 80.0), held_under(50.0, 300.0, 80.0)), (0.0, 0.0, 30.0, 80.0));
}

/// Left for another page, the gallery gives its filtered list back; the first frame back draws the same cards in the same places.
#[test]
fn the_list_given_back_while_away_is_there_in_the_first_frame_back() {
    let (mut g, mut state) = Tall::new();
    g.frames(&mut state, 8);
    g.wheel(&mut state, -400.0);
    state.cards.clear();
    g.frame(&mut state, Vec::new());
    let (at, cards, listed) = (state.scroll_offset, state.cards.clone(), state.shown.len());
    assert!(at > 100.0 && listed >= 16 && !cards.is_empty(), "scrolled {at}, {listed} listed, {} drawn", cards.len());
    // (A made-up gallery never gives anything back: only for this call is it a person's.)
    state.fixture = false;
    assert!(state.has_unseen_cache() && state.let_go_of_unseen_cache());
    assert!(state.shown.is_empty() && !state.has_unseen_cache(), "nothing left to give back: the page is not asked again");
    state.fixture = true;
    g.frame(&mut state, Vec::new());
    assert_eq!((state.shown.len(), state.scroll_offset), (listed, at));
    assert_eq!(state.cards, cards);
}

#[test]
fn clicking_video_tile_opens_in_app_viewer_and_closing_keeps_scroll_position() {
    use egui::{Event, Modifiers, PointerButton};
    let (mut g, mut state) = Tall::new();

    // Initial settle + scroll down.
    for _ in 0..8 {
        g.frame(&mut state, vec![]);
    }
    g.frame(&mut state,
        vec![
            Event::PointerMoved(pos2(400.0, 400.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -320.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            },
        ]);
    for _ in 0..4 {
        g.frame(&mut state, vec![]);
    }
    let scrolled = state.scroll_offset;
    assert!(scrolled > 50.0, "gallery should have scrolled down (got {scrolled})");

    // Find a visible video card rect and click it.
    let visible_card = state
        .cards
        .iter()
        .find(|(_, r)| r.top() >= 180.0 && r.bottom() <= 680.0)
        .map(|(k, r)| (k.clone(), *r))
        .expect("a visible video card");
    let click_at = visible_card.1.center();
    g.frame(&mut state,
        vec![
            Event::PointerMoved(click_at),
            Event::PointerButton { pos: click_at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        ]);
    g.frame(&mut state,
        vec![
            Event::PointerMoved(click_at),
            Event::PointerButton { pos: click_at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ]);
    assert!(state.video_viewer.is_some(), "clicking a video tile must open the in-app VideoViewer");
    assert!(state.dialog.is_none(), "clicking a video tile must not open the still-photo Dialog");
    assert_eq!(state.video_viewer.as_ref().unwrap().entry.key, visible_card.0);

    // Close with Escape and verify scroll position is preserved.
    g.frame(&mut state,
        vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    // (On its way back into its tile.)
    g.frames(&mut state, 40);
    assert!(state.video_viewer.is_none(), "Escape must close the video viewer");
    assert!(
        (state.scroll_offset - scrolled).abs() < 2.0,
        "closing the video viewer must return to the same scroll position (was {scrolled}, now {})",
        state.scroll_offset
    );
}

/// A tile clicked, a video's or a picture's: its window leaves from the tile, comes to rest in the middle, and Escape brings it back onto the
/// tile. (A picture's opened from nearly its full size: on the frame of the click the grid had drawn its card as any
/// other, and the window took it for gone.)
#[test]
fn a_clicked_tiles_window_grows_out_of_it_and_goes_back_into_it() {
    use egui::{Event, Modifiers, PointerButton};
    for video in [true, false] {
        let (mut g, mut state) = Tall::new();
        if !video {
            for e in state.locals.iter_mut().chain(&mut state.fixture_extra) {
                e.local = Some(controller::Local::Picture(format!("nonexistent-test-{}.png", e.key).into()));
            }
            state.shown_key = None;
            state.listed = None;
        }
        g.frames(&mut state, 8);
        g.wheel(&mut state, -320.0);
        let (key, tile) = state.cards.iter().find(|(_, r)| r.top() >= 180.0 && r.bottom() <= 680.0).map(|(k, r)| (k.clone(), *r)).expect("a card in view");
        let window = |s: &State| s.video_viewer.as_ref().map(|v| v.window()).or(s.dialog.as_ref().map(|d| d.window_rect())).filter(|r| r.is_positive());
        let far = |a: Rect, b: Rect| (a.min - b.min).length().max((a.max - b.max).length());
        for pressed in [true, false] {
            let at = tile.center();
            g.frame(&mut state, vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        let mut way = Vec::new();
        for _ in 0..80 {
            way.extend(window(&state));
            g.frame(&mut state, vec![]);
        }
        assert_eq!(state.video_viewer.is_some(), video);
        assert!(far(way[0], tile) < 3.0, "video {video}: it leaves from {:?}, its tile is at {tile:?}", way[0]);
        let open = *way.last().unwrap();
        assert!(open.width() > 1.5 * tile.width() && (open.center().x - 550.0).abs() < 2.0, "video {video}: open at {open:?}");
        assert!(way.iter().any(|r| r.width() > tile.width() + 20.0 && r.width() < open.width() - 20.0), "video {video}: nothing between");

        let mut last = open;
        g.frame(&mut state, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        for _ in 0..80 {
            let Some(now) = window(&state) else { break };
            last = now;
            g.frame(&mut state, vec![]);
        }
        assert!(state.video_viewer.is_none() && state.dialog.is_none(), "video {video}: closed");
        assert!(far(last, state.cards[&key]) < 3.0, "video {video}: it went to {last:?}, its tile is at {:?}", state.cards[&key]);
    }
}

/// A window on its way back into its tile: another tile pressed beside it opens at once, and the window itself pressed opens again.
#[test]
fn a_window_going_back_leaves_the_other_tiles_their_presses() {
    use egui::{Event, Modifiers, PointerButton};
    let (mut g, mut state) = Tall::new();
    for e in state.locals.iter_mut().chain(&mut state.fixture_extra) {
        e.local = Some(controller::Local::Picture(format!("nonexistent-test-{}.png", e.key).into()));
    }
    state.shown_key = None;
    state.listed = None;
    g.frames(&mut state, 8);
    g.wheel(&mut state, -320.0);
    let press = |g: &mut Tall, state: &mut State, at: egui::Pos2| {
        for pressed in [true, false] {
            g.frame(state, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
    };
    let escape = || Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let shown = |s: &State| s.dialog.as_ref().map(|d| (d.entry.key.clone(), d.closing(), d.window_rect()));
    let in_view: Vec<(String, Rect)> = state.cards.iter().filter(|(_, r)| r.top() >= 180.0 && r.bottom() <= 680.0).map(|(k, r)| (k.clone(), *r)).collect();
    let (key, tile) = in_view.iter().min_by(|a, b| a.1.left().total_cmp(&b.1.left())).cloned().expect("a card in view");
    let (other, beside) = in_view.iter().max_by(|a, b| a.1.left().total_cmp(&b.1.left())).cloned().expect("another");
    assert!(!tile.intersects(beside));

    // Itself first: pressed where it still is, it is up again.
    g.frame(&mut state, vec![Event::PointerMoved(tile.center())]);
    press(&mut g, &mut state, tile.center());
    g.frames(&mut state, 60);
    g.frame(&mut state, vec![Event::PointerMoved(tile.center()), escape()]);
    g.frames(&mut state, 1);
    let at = shown(&state).filter(|(_, closing, _)| *closing).expect("it goes back").2.center();
    g.frame(&mut state, vec![Event::PointerMoved(at)]);
    press(&mut g, &mut state, at);
    assert_eq!(shown(&state).map(|(k, closing, _)| (k, closing)), Some((key.clone(), false)), "open again");

    // Then the other one, as soon as the window has left it.
    g.frames(&mut state, 60);
    g.frame(&mut state, vec![escape()]);
    g.frame(&mut state, vec![Event::PointerMoved(beside.center())]);
    for _ in 0..40 {
        if shown(&state).is_none_or(|(_, _, r)| !r.expand(4.0).contains(beside.center())) {
            break;
        }
        g.frame(&mut state, vec![]);
    }
    assert!(shown(&state).is_some_and(|(k, closing, _)| k == key && closing), "the first is still on its way");
    // (One frame more: which layer takes a press is what the frame before said.)
    g.frame(&mut state, vec![]);
    // In the frame of the press too the first one is drawn: its tile's place is empty for it.
    for pressed in [true, false] {
        g.frame(&mut state, vec![Event::PointerButton { pos: beside.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        let drawn = g.ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Foreground));
        assert!(drawn, "pressed {pressed}: a window is there");
    }
    assert_eq!(shown(&state).map(|(k, closing, _)| (k, closing)), Some((other, false)));
}

#[test]
fn instance_popover_resolves_profile_and_world_pictures_from_known_state() {
    let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
    let me_id = "usr_00000000-0000-4000-8000-000000000001".to_string();
    let friend_id = "usr_00000000-0000-4000-8000-000000000002".to_string();
    let stranger_id = "usr_00000000-0000-4000-8000-000000000003".to_string();
    let world_id = "wrld_00000000-0000-4000-8000-000000000099".to_string();
    snap.launcher.set(orbiters_core::launcher::LauncherState {
        me: Some(orbiters_core::launcher::Friend {
            id: me_id.clone(),
            name: "junowave".into(),
            look: orbiters_core::launcher::Look { icon: "https://api.vrchat.cloud/api/1/file/file_me/1/file".into(), ..Default::default() },
            ..Default::default()
        }),
        friends: vec![orbiters_core::launcher::Friend {
            id: friend_id.clone(),
            name: "EmberBeard".into(),
            look: orbiters_core::launcher::Look { icon: "https://api.vrchat.cloud/api/1/file/file_friend/1/file".into(), ..Default::default() },
            whereabouts: orbiters_core::launcher::Whereabouts::World(orbiters_core::launcher::Place {
                world_id: world_id.clone(),
                world_name: "New Kyoto".into(),
                world_picture: "https://api.vrchat.cloud/api/1/file/file_world/1/file".into(),
                instance_id: "58066~hidden(usr_test)~region(eu)".into(),
                access: orbiters_core::launcher::InstanceAccess::FriendsPlus,
                region: "eu".into(),
            }),
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut entry = controller::remote_entry(orbiters_core::shares::Item::default());
    entry.remote = None;
    entry.world_id = world_id.clone();
    entry.world_name = "New Kyoto".into();
    entry.instance = Some("58066~hidden(usr_test)~region(eu)".into());
    let face = |user: &str, file: &str| PersonPicture::Vrchat { user: Some(user.into()), url: format!("https://api.vrchat.cloud/api/1/file/{file}/1/file") };
    for (id, name, shown) in [
        // The signed-in person by display name (even without id); a friend by id, or by display name in any case.
        (None, "junowave", face(&me_id, "file_me")),
        (Some(&friend_id), "EmberBeard", face(&friend_id, "file_friend")),
        (None, "emberbeard", face(&friend_id, "file_friend")),
        // Non-friend keeps their user_id for local kept_face fallback, without inventing a URL.
        (Some(&stranger_id), "Stranger", PersonPicture::UserOnly(stranger_id.clone())),
    ] {
        assert_eq!(resolve_person_picture(&snap, &entry, id.map(String::as_str), name), Some(shown), "{name}");
    }
    // Shared capture author resolves to their Orbiters remote avatar when not in VRChat friends.
    let mut shared_entry = entry.clone();
    shared_entry.remote = Some(Box::new(orbiters_core::shares::Item {
        from: Some(orbiters_core::shares::Person {
            id: 42,
            name: "Mika".into(),
            avatar_url: Some("https://orbiters.cc/avatars/mika.png".into()),
            ..Default::default()
        }),
        ..Default::default()
    }));
    assert_eq!(
        resolve_person_picture(&snap, &shared_entry, None, "Mika"),
        Some(PersonPicture::Remote {
            key: "person-42".into(),
            url: "https://orbiters.cc/avatars/mika.png".into(),
        })
    );
    // World thumbnail resolves from launcher's known world picture.
    let scope = crate::controller::vrchat_data::Scope::of(&snap);
    assert_eq!(
        resolve_world_picture(&snap, &scope, &entry, None, true),
        Some(crate::worlds::Picture::World {
            scope: scope.clone(),
            world_id: world_id.clone(),
            url: "https://api.vrchat.cloud/api/1/file/file_world/1/file".into(),
        })
    );
}

#[test]
fn a_merged_roster_names_each_person_once_and_keeps_any_known_id() {
    let merged = merge_instance_roster(
        vec![(None, "EmberBeard".into())],
        vec![(Some("usr_1".into()), "EmberBeard".into()), (Some("usr_2".into()), "Alex".into())],
    );
    assert_eq!(merged, vec![(Some("usr_2".into()), "Alex".into()), (Some("usr_1".into()), "EmberBeard".into())]);
}

/// Batch 1220 item 2: focusing a newly recorded video clears incompatible filters/search, scrolls directly to the
/// video card even when already on Photos & captures, and lights its highlight.
#[test]
fn focus_video_clears_hiding_filters_and_scrolls_to_target_card() {
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    anim::set_live(&ctx, false);

    let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::pages::capture::tests::Recorder::default());
    let snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
    let mut toasts = orbiters_ui::toast::Toasts::default();
    let mut capture = crate::pages::capture::State::default();
    let mut projects = crate::pages::projects::State::default();

    let make_video = |i: usize| {
        let path = std::path::PathBuf::from(format!(r"C:\made-up\Videos\clip-{i:02}.mp4"));
        let mut e = controller::remote_entry(orbiters_core::shares::Item::default());
        e.remote = None;
        e.key = path.to_string_lossy().into_owned();
        e.world_name = "After The Rain".into();
        e.taken = 1_765_000_000 - i as u64 * 60;
        e.size = Some([960, 540]);
        e.local = Some(controller::Local::Video { path, duration_s: 14.0, notes: String::new(), favorite: false });
        e
    };
    let mut state = State::default();
    state.fixture = true;
    // Prime account state so follow_locals does not treat frame 0 as an account switch.
    let _ = state.account.see(&snap.account, snap.settings.development);
    let vids: Vec<Entry> = (0..12).map(make_video).collect();
    state.locals = vids.clone();
    state.fixture_extra = vids;
    // Simulate user already on Photos & captures with an unrelated filter + search query.
    state.filter = Filter::Shared;
    state.query = "unrelated".into();

    let target = std::path::PathBuf::from(r"C:\made-up\Videos\clip-08.mp4");
    state.focus_video(&target, 1.0);
    assert_eq!(state.filter, Filter::All, "incompatible Shared filter reset so local video is visible");
    assert!(state.query.is_empty(), "stale search query cleared so target video is visible");

    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 720.0))),
        time: Some(1.1),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        let _ = show(ui, &mut cx, &mut state, &mut capture, &mut projects);
    });
    out.textures_delta.clear();
    assert_eq!(state.focus_video_scrolled(), 1, "gallery scrolled directly to the focused video card");
    assert!(state.focus_video.as_ref().is_some_and(|f| f.lit_since.is_some()), "highlight glow started on the video card");
}

/// Owner, 2026-12-22: only the 3D captures. This computer's, those on Orbiters and those shared: no picture, no video, no
/// community's or asset's picture, and Orbiters is asked for captures alone.
#[test]
fn the_3d_filter_shows_captures_and_nothing_else() {
    use orbiters_core::shares::{Item, Kind};
    let of = |key: &str, local: Option<controller::Local>, kind: Option<Kind>| {
        let mut e = controller::remote_entry(Item::default());
        e.key = key.into();
        e.local = local;
        e.remote = kind.map(|kind| Box::new(Item { kind, ..Default::default() }));
        e
    };
    let at = |name: &str| std::path::PathBuf::from("C:\\made-up").join(name);
    let entries = [
        (of("session", Some(controller::Local::Session(at("s"))), None), true),
        (of("shared capture", None, Some(Kind::Capture)), true),
        (of("device:a:3d", None, None), true),
        (of("picture", Some(controller::Local::Picture(at("p.png"))), None), false),
        (of("shared picture", None, Some(Kind::Picture)), false),
        (of("video", Some(controller::Local::Video { path: at("v.mp4"), duration_s: 3.0, notes: String::new(), favorite: false }), None), false),
        (of("device:a", None, None), false),
        (of("community:1", None, None), false),
        (of("asset:1", None, None), false),
    ];
    for (e, captured) in &entries {
        assert_eq!(Filter::Captures.shows(e), *captured, "{}", e.key);
        assert!(Filter::All.shows(e), "{}", e.key);
    }
    assert_eq!(Filter::Captures.kind(), Some(Kind::Capture));
    assert_eq!(Filter::All.kind(), None);
    assert!(Filter::Captures.own() && !Filter::Captures.communities() && !Filter::Captures.assets());
}
