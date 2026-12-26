//! The list read page by page against a made-up VRChat (10WH: friends as they come): who may be pressed meanwhile, that nobody else
//! learns of a list that is not whole, what VRChat says live in between, and what a cut costs.
use super::*;
use crate::state::Snapshot;
use orbiters_core::slice::Slice;
use orbiters_core::vrchat_api::{Routed, Sent};

const ME: &str = "usr_test";

fn id(n: usize) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}
fn person(n: usize, online: bool) -> serde_json::Value {
    let (status, location, platform) = if online { ("active", "private", "standalonewindows") } else { ("offline", "offline", "") };
    json!({"id": id(n), "displayName": format!("Friend {n}"), "status": status, "location": location, "platform": platform, "tags": []})
}
fn message(kind: &str, n: usize) -> String {
    let content = match kind {
        "friend-offline" | "friend-delete" => json!({"userId": id(n), "platform": ""}),
        _ => json!({"userId": id(n), "location": "private", "platform": "standalonewindows", "canRequestInvite": true, "user": person(n, true)}),
    };
    json!({"type": kind, "content": content.to_string()}).to_string()
}

type Act = Box<dyn FnMut(&Shared) + Send>;

/// A made-up VRChat with this many friends online (from 0) and offline (after them). `fails`: requests with this in their address
/// are answered with an error. `acts`: done while such a request is on its way, before it is answered.
#[derive(Default)]
struct World {
    online: usize,
    offline: usize,
    fails: Mutex<Option<&'static str>>,
    acts: Mutex<Vec<(&'static str, Act)>>,
}

impl World {
    fn new(online: usize, offline: usize) -> Arc<Self> {
        Arc::new(World { online, offline, ..Default::default() })
    }
    fn when(&self, asked: &'static str, act: impl for<'a> FnMut(&'a Shared) + Send + 'static) {
        self.acts.lock().unwrap().push((asked, Box::new(act)));
    }
    fn signs_in(self: &Arc<Self>, c: &Shared) -> Arc<Mutex<Vec<Sent>>> {
        let (world, ctl) = (self.clone(), Arc::downgrade(c));
        c.test_vrchat_routed(Arc::new(move |sent: &Sent| {
            let path = sent.url.split("/api/1").nth(1).unwrap_or_default();
            if let Some(c) = ctl.upgrade() {
                let mut acts = std::mem::take(&mut *world.acts.lock().unwrap());
                acts.iter_mut().filter(|(asked, _)| path.contains(asked)).for_each(|(_, act)| act(&c));
                world.acts.lock().unwrap().extend(acts);
            }
            if world.fails.lock().unwrap().is_some_and(|f| path.contains(f)) {
                return Routed::Answer(503, json!({}));
            }
            if path.starts_with("/auth/user/friends") {
                let offset: usize = path.split("offset=").nth(1).and_then(|o| o.parse().ok()).unwrap();
                let of = if path.contains("offline=true") { world.online..world.online + world.offline } else { 0..world.online };
                let online = !path.contains("offline=true");
                return Routed::Answer(200, json!(of.skip(offset).take(100).map(|n| person(n, online)).collect::<Vec<_>>()));
            }
            match path.split('?').next().unwrap() {
                "/auth/user" => Routed::Answer(200, json!({"id": ME, "displayName": "Me", "status": "active", "tags": []})),
                "/favorite/groups" => Routed::Answer(200, json!([{"name": "group_0", "displayName": "best", "type": "friend"}])),
                "/favorites" => Routed::Answer(200, json!([{"type": "friend", "favoriteId": id(0), "tags": ["group_0"]}])),
                "/auth/user/notifications" | "/notifications" => Routed::Answer(200, json!([])),
                p if p.ends_with("/boop") || p.starts_with("/requestInvite/") => Routed::Answer(200, json!({"success": {"message": "ok"}})),
                _ => Routed::Answer(404, json!({})),
            }
        }))
    }
}

fn list_calls(sent: &Arc<Mutex<Vec<Sent>>>) -> Vec<String> {
    sent.lock().unwrap().iter().map(|s| s.url.split("/api/1").nth(1).unwrap_or_default().to_string()).collect()
}
/// The next try is now, not in half a minute.
fn try_again(c: &Shared) {
    c.launcher.lock().unwrap().retry_at = Some(Instant::now());
    c.launcher_tick();
}
fn coming(snap: &Snapshot, n: usize) -> Option<orbiters_core::launcher::Friend> {
    snap.friends_coming.as_ref()?.friends.iter().find(|f| f.id == id(n)).cloned()
}
fn says(c: &Shared, message: &str) {
    let pipeline = the_pipeline(c);
    assert!(c.launcher_message_of(&pipeline, message));
}

/// The main thing: whoever acts on the list (the friend log, alerts, automations, sessions, the overlay, the other devices) reads
/// `launcher`, and is woken by its change alone. It is the very same from the first page to the last request, while the friends in
/// so far are beside it; then it changes once, whole. And no request is asked that was not before.
#[test]
fn the_list_itself_changes_once_when_everyone_is_in() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(150, 130);
    let seen: Arc<Mutex<Vec<(usize, bool)>>> = Arc::default();
    let first: Arc<Mutex<Option<Slice<LauncherState>>>> = Arc::default();
    let (notes, start) = (seen.clone(), first.clone());
    // (Every request of the read has one of these in it.)
    for asked in ["/friends", "/favorite", "/notifications"] {
        let (notes, start) = (notes.clone(), start.clone());
        world.when(asked, move |c| {
            let view = c.view();
            let same = Slice::same(start.lock().unwrap().get_or_insert_with(|| view.launcher.clone()), &view.launcher);
            notes.lock().unwrap().push((view.friends_coming.as_ref().map_or(0, |f| f.friends.len()), same));
        });
    }
    let sent = world.signs_in(&c);
    c.launcher_tick();
    let calls = list_calls(&sent);
    assert_eq!(calls.len(), 2 + 2 + 2 + 1 + 2, "as many as ever: {calls:?}");
    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().all(|(_, same)| *same), "nobody is told of a list that is not whole: {seen:?}");
    let counts: Vec<usize> = seen.iter().map(|(n, _)| *n).collect();
    assert_eq!(counts, [0, 100, 150, 150, 150, 250, 280, 280], "each page as it came (the account's own request is not among these)");
    let view = c.view();
    assert_eq!((view.launcher.friends.len(), view.launcher.kept, view.launcher.loading), (280, None, false));
    assert!(view.friends_coming.is_none(), "and nothing beside it any more");
    assert_eq!(view.launcher.friend(&id(0)).unwrap().favourite_groups, ["group_0"]);
}

/// A list kept from the last run stays as it was for everyone until the whole one replaces it: a friend whose page is still to come
/// is never missing from it.
#[test]
fn a_kept_list_stays_whole_until_the_new_one_is() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 101);
    let missing: Arc<Mutex<Vec<bool>>> = Arc::default();
    let notes = missing.clone();
    world.when("offline=true", move |c| {
        let view = c.view();
        notes.lock().unwrap().push(view.launcher.kept.is_some() && view.launcher.friend(&id(101)).is_some() && coming(&view, 101).is_none());
    });
    let _sent = world.signs_in(&c);
    c.update(|s| {
        s.launcher.source = Source::SignedIn { user_id: ME.into(), name: "Me".into() };
        s.launcher.kept = Some(now() - 3600);
        s.launcher.friends = [0, 101].map(|n| launcher_feed::friend(&person(n, true), true).unwrap()).into();
    });
    c.launcher_tick();
    assert_eq!(*missing.lock().unwrap(), [true, true]);
    assert_eq!((c.view().launcher.kept, c.view().launcher.friends.len()), (None, 102));
}

/// What VRChat says live while pages come: newer than the person's page, it wins; older, the page does. Said of those on show at
/// once, and never of the list itself before it is whole.
#[test]
fn a_change_between_two_pages_is_neither_lost_nor_undone() {
    let c = controller(Arc::new(Pretend::default()));
    // 0..2 online, 2..104 offline.
    let world = World::new(2, 102);
    let shown: Arc<Mutex<Option<Presence>>> = Arc::default();
    // Friend 0's page is in: they go offline. Friend 3 comes online before the page that says they are offline is asked for (it is
    // the older word), friend 4 once it was.
    world.when("/favorite/groups", |c| {
        says(c, &message("friend-offline", 0));
        says(c, &message("friend-online", 3));
    });
    let note = shown.clone();
    world.when("offline=true&n=100&offset=100", move |c| {
        *note.lock().unwrap() = coming(&c.view(), 0).map(|f| f.presence);
        assert!(c.view().launcher.friends.is_empty());
        says(c, &message("friend-online", 4));
        says(c, &message("friend-delete", 5));
    });
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(*shown.lock().unwrap(), Some(Presence::Offline), "on show as it was said");
    assert_eq!(presence_of(&c, &id(0)), Some(Presence::Offline), "newer than their page");
    assert_eq!(presence_of(&c, &id(1)), Some(Presence::InGame));
    assert_eq!(presence_of(&c, &id(3)), Some(Presence::Offline), "older than their page");
    assert_eq!(presence_of(&c, &id(4)), Some(Presence::InGame));
    assert_eq!(presence_of(&c, &id(5)), None, "no friend any more");
    assert_eq!(c.view().launcher.friends.len(), 103);
}

/// The list read again half an hour later, with VRChat's messages coming all along: each is on show at once, as ever, and what it
/// changed after its page was asked for is still so once the new list is in.
#[test]
fn a_later_read_undoes_nothing_said_meanwhile() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(2, 1);
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(c.view().launcher.friends.len(), 3);
    let at_once: Arc<Mutex<Vec<(Option<Presence>, bool)>>> = Arc::default();
    let note = at_once.clone();
    world.when("offline=true", move |c| {
        says(c, &message("friend-offline", 1));
        note.lock().unwrap().push((presence_of(c, &id(1)), c.view().friends_coming.is_some()));
    });
    c.launcher_due_for_tests();
    c.launcher_tick();
    assert_eq!(*at_once.lock().unwrap(), [(Some(Presence::Offline), false)], "on the whole list, nothing beside it");
    assert_eq!(presence_of(&c, &id(1)), Some(Presence::Offline));
}

/// Someone who comes online between the list's making and its showing is said to come online once, after it is on show: not to the
/// old list, lost in the new one and said again.
#[test]
fn a_change_at_the_very_end_is_said_once() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 1);
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    let before: Arc<Mutex<Option<Presence>>> = Arc::default();
    let note = before.clone();
    c.vrchat_login.lock().unwrap().between = Some(Box::new(move |c, at| {
        if at == "commit" && note.lock().unwrap().is_none() {
            says(c, &message("friend-online", 1));
            *note.lock().unwrap() = presence_of(c, &id(1));
        }
    }));
    c.launcher_due_for_tests();
    c.launcher_tick();
    assert_eq!(*before.lock().unwrap(), Some(Presence::Offline), "it waits for the new list");
    assert_eq!(presence_of(&c, &id(1)), Some(Presence::InGame), "and is on it");
}

/// A cut in the middle of the very first read: those who are in stay on show and may be booped and asked, the list is still
/// nobody's, and the next try asks only for what is missing.
#[test]
fn a_cut_keeps_the_pages_that_are_in() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(120, 150);
    *world.fails.lock().unwrap() = Some("offline=true&n=100&offset=100");
    let sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(list_calls(&sent).len(), 6, "{:?}", list_calls(&sent));
    let view = c.view();
    let on_show = view.friends_coming.as_ref().expect("those who are in");
    assert_eq!((on_show.friends.len(), on_show.user_id.as_str(), on_show.failed.is_some()), (220, ME, true));
    assert!(view.launcher.friends.is_empty() && !matches!(view.launcher.source, Source::SignedIn { .. }), "no list of the account's yet");
    // Someone who is in may be pressed, and shows the cool-down.
    assert_eq!(c.launcher_do(mine(Action::Boop { to: id(7), emoji: None })), Some(Notice::Sent { to: id(7), action: SentKind::Boop }));
    assert_eq!(c.launcher_do(mine(Action::RequestInvite { to: id(8) })), Some(Notice::Sent { to: id(8), action: SentKind::RequestInvite }));
    assert!(coming(&c.view(), 7).unwrap().boop_ready_at.is_some());
    // Their window opens, and stays open when the list is whole.
    c.launcher_do(mine(Action::OpenProfile { id: id(7) }));
    assert_eq!(c.view().launcher.profile.as_ref().map(|p| (p.friend.name.clone(), p.stranger)), Some(("Friend 7".into(), false)));
    // Another account's press sends nothing.
    let asked = sent.lock().unwrap().len();
    assert!(matches!(c.launcher_do(Action::As { account: "usr_other".into(), action: Box::new(Action::Boop { to: id(9), emoji: None }) }), Some(Notice::Failed { .. })));
    assert_eq!(sent.lock().unwrap().len(), asked);
    *world.fails.lock().unwrap() = None;
    try_again(&c);
    let calls = list_calls(&sent).split_off(asked);
    assert_eq!(calls.len(), 4, "the page that did not come and what is after it: {calls:?}");
    assert!(calls[0].contains("offline=true&n=100&offset=100"));
    let view = c.view();
    assert_eq!((view.launcher.friends.len(), view.friends_coming.is_none()), (270, true));
    assert!(view.launcher.friend(&id(7)).unwrap().boop_ready_at.is_some());
    assert_eq!(view.launcher.profile.as_ref().map(|p| p.friend.name.as_str()), Some("Friend 7"));
}

/// After a longer cut with VRChat's messages down, who is online is asked again (it is what changes); the offline pages stay.
#[test]
fn after_a_long_cut_only_who_is_online_is_asked_again() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(120, 150);
    *world.fails.lock().unwrap() = Some("offline=true&n=100&offset=100");
    let sent = world.signs_in(&c);
    c.launcher_tick();
    let asked = sent.lock().unwrap().len();
    *world.fails.lock().unwrap() = None;
    {
        let mut rt = c.launcher.lock().unwrap();
        let read = rt.reading.as_mut().expect("the pages that are in");
        read.last = Instant::now().checked_sub(MISSED_AFTER + Duration::from_secs(1)).expect("this computer started a while ago");
    }
    try_again(&c);
    let calls = list_calls(&sent).split_off(asked);
    assert_eq!(calls.len(), 6, "{calls:?}");
    assert!(calls[0].contains("offline=false") && calls[1].contains("offline=false") && calls[2].contains("offline=true&n=100&offset=100"), "{calls:?}");
    assert_eq!(c.view().launcher.friends.len(), 270);
}

/// Another VRChat account, or none: what was in goes with the first word of it, before anything of the other's is read.
#[test]
fn an_account_switch_or_a_sign_out_drops_the_pages_at_once() {
    for other in [Some("usr_other"), None] {
        let c = controller(Arc::new(Pretend::default()));
        let world = World::new(3, 0);
        *world.fails.lock().unwrap() = Some("/favorite/groups");
        let _sent = world.signs_in(&c);
        c.launcher_tick();
        c.launcher_do(mine(Action::OpenProfile { id: id(1) }));
        assert!(c.view().friends_coming.is_some() && c.view().launcher.profile.is_some());
        match other {
            Some(user) => c.test_vrchat_user(user),
            None => c.update(|s| s.vrchat_login.user = None),
        }
        let view = c.view();
        assert!(view.friends_coming.is_none() && view.launcher.profile.is_none(), "{other:?}");
        assert!(c.launcher_sender(Some(ME)).is_err());
        // The other's own read starts from its first page.
        if let Some(user) = other {
            let (_, calls) = c.test_vrchat_as(user, vec![(503, json!({}))]);
            c.launcher_tick();
            assert!(calls.lock().unwrap()[0].1.contains("offline=false&n=100&offset=0"));
            assert!(c.view().friends_coming.is_none());
        }
    }
}

/// VRChat's messages are listened to from before the first page.
#[test]
fn the_live_messages_come_first() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 0);
    let there: Arc<Mutex<Option<bool>>> = Arc::default();
    let note = there.clone();
    world.when("offline=false", move |c| *note.lock().unwrap() = Some(c.launcher.lock().unwrap().pipeline.is_some()));
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(*there.lock().unwrap(), Some(true));
}
