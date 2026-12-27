//! The list read page by page against a made-up VRChat (10WH: friends as they come): who may be pressed meanwhile, that nobody else
//! learns of a list that is not whole, what VRChat says live in between, and what a cut costs.
use super::*;
use crate::state::Snapshot;
use orbiters_core::slice::Slice;
use orbiters_core::vrchat_api::{Routed, Sent};

/// (A real id: an account whose answer names none is nobody's list.)
const ME: &str = "usr_00000000-0000-4000-8000-0000000000ee";

fn id(n: usize) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}
fn person_at(n: usize, location: &str) -> serde_json::Value {
    let (status, platform) = if location == "offline" { ("offline", "") } else { ("active", "standalonewindows") };
    json!({"id": id(n), "displayName": format!("Friend {n}"), "status": status, "location": location, "platform": platform, "tags": []})
}
fn person(n: usize, online: bool) -> serde_json::Value {
    person_at(n, if online { "private" } else { "offline" })
}
fn message(kind: &str, n: usize) -> String {
    let content = match kind {
        "friend-offline" | "friend-delete" => json!({"userId": id(n), "platform": ""}),
        _ => json!({"userId": id(n), "location": "private", "platform": "standalonewindows", "canRequestInvite": true, "user": person(n, true)}),
    };
    json!({"type": kind, "content": content.to_string()}).to_string()
}
fn by_me(action: Action) -> Action {
    Action::As { account: ME.into(), action: Box::new(action) }
}

type Act = Box<dyn FnMut(&Shared) + Send>;

/// How a request goes wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fails {
    With(u16),
    /// No answer at all.
    Unreachable,
}

/// A made-up VRChat with this many friends online (from 0) and offline (after them). `fails`: requests with this in their address
/// go wrong. `acts`: done while such a request is on its way, before it is answered ("/auth/user" is that very one, not the
/// friends under it). `places`: where someone online is (else in private).
#[derive(Default)]
struct World {
    online: usize,
    offline: usize,
    fails: Mutex<Option<(&'static str, Fails)>>,
    acts: Mutex<Vec<(&'static str, Act)>>,
    places: Mutex<HashMap<usize, String>>,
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
        c.test_account();
        c.test_vrchat_for_member(Some(ME), Arc::new(move |sent: &Sent| {
            let path = sent.url.split("/api/1").nth(1).unwrap_or_default();
            if let Some(c) = ctl.upgrade() {
                let mut acts = std::mem::take(&mut *world.acts.lock().unwrap());
                acts.iter_mut().filter(|(asked, _)| if *asked == "/auth/user" { path == *asked } else { path.contains(asked) }).for_each(|(_, act)| act(&c));
                world.acts.lock().unwrap().extend(acts);
            }
            match *world.fails.lock().unwrap() {
                Some((f, Fails::With(status))) if path.contains(f) => return Routed::Answer(status, json!({})),
                Some((f, Fails::Unreachable)) if path.contains(f) => return Routed::Drop,
                _ => {}
            }
            if path.starts_with("/auth/user/friends") {
                let offset: usize = path.split("offset=").nth(1).and_then(|o| o.parse().ok()).unwrap();
                let of = if path.contains("offline=true") { world.online..world.online + world.offline } else { 0..world.online };
                let online = !path.contains("offline=true");
                return Routed::Answer(200, json!(of.skip(offset).take(100).map(|n| match world.places.lock().unwrap().get(&n) {
                    Some(place) if online => person_at(n, place),
                    _ => person(n, online),
                }).collect::<Vec<_>>()));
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

/// What was asked, but for the names of the worlds friends are in (asked on their own, once the list is there).
fn list_calls(sent: &Arc<Mutex<Vec<Sent>>>) -> Vec<String> {
    sent.lock().unwrap().iter().map(|s| s.url.split("/api/1").nth(1).unwrap_or_default().to_string()).filter(|p| !p.starts_with("/worlds/")).collect()
}
/// The next try is now, not in half a minute.
fn try_again(c: &Shared) {
    c.launcher.lock().unwrap().retry_at = Some(Instant::now());
    c.launcher_tick();
}
fn coming(snap: &Snapshot, n: usize) -> Option<orbiters_core::launcher::Friend> {
    snap.friends_coming.as_ref()?.friends.iter().find(|f| f.id == id(n)).cloned()
}
/// Every friends list published from now on, in order, as whoever acts on it is handed it (on this very thread: the reads here run
/// on it).
struct Published;
thread_local! {
    static PUBLISHED: std::cell::RefCell<Vec<Slice<LauncherState>>> = const { std::cell::RefCell::new(Vec::new()) };
}
impl Published {
    fn from_now(c: &Shared) -> Self {
        fn note(snap: &Snapshot) -> bool {
            PUBLISHED.with(|all| {
                let mut all = all.borrow_mut();
                if !all.last().is_some_and(|last| Slice::same(last, &snap.launcher)) {
                    all.push(snap.launcher.clone());
                }
            });
            false
        }
        PUBLISHED.with(|all| all.borrow_mut().clear());
        c.schedule_with(crate::controller::scheduler::Lane::Local, "test-published", note, false, |_| crate::controller::scheduler::Step::Wait(None));
        Published
    }
    fn lists(&self) -> Vec<Slice<LauncherState>> {
        PUBLISHED.with(|all| all.borrow().clone())
    }
    /// How often friend `n` went from not in the game to in it, and what the friend log makes of all of it about them.
    fn arrivals(&self, n: usize) -> (usize, Vec<orbiters_core::friend_journal::Kind>) {
        let lists = self.lists();
        let there: Vec<bool> = lists.iter().map(|l| l.friend(&id(n)).is_some_and(|f| f.presence == Presence::InGame)).collect();
        let mut log = orbiters_core::friend_journal::Observer::default();
        let events = lists.iter().enumerate().flat_map(|(i, l)| log.observe(ME, l, 1_000_000 * i as i64)).filter(|e| e.user_id == id(n)).map(|e| e.kind).collect();
        (there.windows(2).filter(|w| !w[0] && w[1]).count(), events)
    }
}
fn seconds_ago(s: u64) -> Instant {
    Instant::now().checked_sub(Duration::from_secs(s)).expect("this computer started a while ago")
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
    for asked in ["/friends", "/favorite", "/auth/user", "/notifications"] {
        let (notes, start) = (notes.clone(), start.clone());
        world.when(asked, move |c| {
            let view = c.view();
            let same = Slice::same(start.lock().unwrap().get_or_insert_with(|| view.launcher.clone()), &view.launcher);
            notes.lock().unwrap().push((view.friends_coming.as_ref().map_or(0, |f| f.friends.len()), same));
        });
    }
    let sent = world.signs_in(&c);
    let published = Published::from_now(&c);
    c.launcher_tick();
    let calls = list_calls(&sent);
    assert_eq!(calls.len(), 2 + 2 + 2 + 1 + 2, "as many as ever: {calls:?}");
    let lists: Vec<usize> = published.lists().iter().map(|l| l.friends.len()).collect();
    assert!(lists.iter().all(|n| *n == 0 || *n == 280) && lists.ends_with(&[280]) && lists.windows(2).filter(|w| w[0] != w[1]).count() == 1, "none, then all: {lists:?}");
    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().all(|(_, same)| *same), "nobody is told of a list that is not whole: {seen:?}");
    let counts: Vec<usize> = seen.iter().map(|(n, _)| *n).collect();
    assert_eq!(counts, [0, 100, 150, 150, 150, 250, 280, 280, 280], "each page as it came");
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
/// old list, lost in the new one and said again. Counted over every list anyone was handed.
#[test]
fn a_change_at_the_very_end_is_said_once() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 1);
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    let published = Published::from_now(&c);
    let said: Arc<Mutex<bool>> = Arc::default();
    let note = said.clone();
    c.vrchat_login.lock().unwrap().between = Some(Box::new(move |c, at| {
        if at == "commit" && !std::mem::replace(&mut *note.lock().unwrap(), true) {
            says(c, &message("friend-online", 1));
        }
    }));
    c.launcher_due_for_tests();
    c.launcher_tick();
    assert!(*said.lock().unwrap());
    assert_eq!(presence_of(&c, &id(1)), Some(Presence::InGame));
    let (came, events) = published.arrivals(1);
    assert_eq!((came, events.iter().filter(|e| **e == orbiters_core::friend_journal::Kind::Online).count()), (1, 1), "{events:?}");
}

/// A cut in the middle of the very first read: those who are in stay on show and may be booped and asked, the list is still
/// nobody's, and the next try asks only for what is missing.
#[test]
fn a_cut_keeps_the_pages_that_are_in() {
    let machine = Arc::new(Pretend { installed: true, ..Default::default() });
    let c = controller(machine.clone());
    let world = World::new(120, 150);
    *world.fails.lock().unwrap() = Some(("offline=true&n=100&offset=100", Fails::With(503)));
    world.places.lock().unwrap().insert(9, format!("{W}:9~region(eu)"));
    let sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(list_calls(&sent).len(), 6, "{:?}", list_calls(&sent));
    let view = c.view();
    let on_show = view.friends_coming.as_ref().expect("those who are in");
    assert_eq!((on_show.friends.len(), on_show.user_id.as_str(), on_show.failed.is_some()), (220, ME, true));
    assert!(view.launcher.friends.is_empty() && !matches!(view.launcher.source, Source::SignedIn { .. }), "no list of the account's yet");
    // Someone who is in may be pressed, and shows the cool-down.
    assert_eq!(c.launcher_do(by_me(Action::Boop { to: id(7), emoji: None })), Some(Notice::Sent { to: id(7), action: SentKind::Boop }));
    assert_eq!(c.launcher_do(by_me(Action::RequestInvite { to: id(8) })), Some(Notice::Sent { to: id(8), action: SentKind::RequestInvite }));
    assert!(coming(&c.view(), 7).unwrap().boop_ready_at.is_some());
    // And joined where they are.
    let Whereabouts::World(place) = coming(&c.view(), 9).unwrap().whereabouts else { panic!("friend 9 is in a world") };
    // (The look above found nothing here that runs VRChat where the test runs on a Mac.)
    c.update(|s| s.launcher.possible.play = true);
    let went = c.launcher_do(by_me(Action::Play { mode: LaunchMode::Desktop, destination: Some(place.clone()) }));
    assert!(matches!(went, Some(Notice::Sent { .. })), "{went:?}");
    assert!(machine.started.lock().unwrap()[0].contains(&orbiters_core::vrchat_launch::link(&place.world_id, &place.instance_id)), "{:?}", machine.started.lock().unwrap());
    // What is said of a press names them as their row does.
    assert_eq!(c.view().friend_of(ME, &id(7)).map(|f| f.name.clone()), Some("Friend 7".into()));
    // Their window opens, and stays open when the list is whole.
    c.launcher_do(by_me(Action::OpenProfile { id: id(7) }));
    assert_eq!(c.view().launcher.profile.as_ref().map(|p| (p.friend.name.clone(), p.stranger)), Some(("Friend 7".into(), false)));
    // Another account's press sends nothing.
    let asked = list_calls(&sent).len();
    assert!(matches!(c.launcher_do(Action::As { account: "usr_other".into(), action: Box::new(Action::Boop { to: id(9), emoji: None }) }), Some(Notice::Failed { .. })));
    assert_eq!(list_calls(&sent).len(), asked);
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
    *world.fails.lock().unwrap() = Some(("offline=true&n=100&offset=100", Fails::Unreachable));
    let sent = world.signs_in(&c);
    c.launcher_tick();
    let asked = list_calls(&sent).len();
    *world.fails.lock().unwrap() = None;
    {
        let mut rt = c.launcher.lock().unwrap();
        rt.following.pipeline_down = Some(seconds_ago(31));
        rt.reading.as_mut().expect("the pages that are in").online_at = Some(seconds_ago(31));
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
        *world.fails.lock().unwrap() = Some(("/favorite/groups", Fails::With(503)));
        let _sent = world.signs_in(&c);
        c.launcher_tick();
        c.launcher_do(by_me(Action::OpenProfile { id: id(1) }));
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

/// The very first page fails while another tool's copy of the account's friends is on show: the copy stays, as ever, and no empty list
/// of the account's takes its place. The first page that comes does.
#[test]
fn a_first_page_that_fails_takes_nobody_away() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(3, 101);
    *world.fails.lock().unwrap() = Some(("offline=false", Fails::With(503)));
    let sent = world.signs_in(&c);
    c.update(|s| {
        s.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: true, account: ME.into() };
        s.launcher.friends = vec![launcher_feed::friend(&person(1, true), true).unwrap()];
    });
    c.launcher_tick();
    let view = c.view();
    assert_eq!(list_calls(&sent).len(), 1);
    assert!(view.friends_coming.is_none(), "{:?}", view.friends_coming);
    assert_eq!(view.launcher.friends.len(), 1, "the copy");
    *world.fails.lock().unwrap() = Some(("/favorite/groups", Fails::With(503)));
    try_again(&c);
    assert_eq!(c.view().friends_coming.as_ref().map(|c| c.friends.len()), Some(3), "the first page");
}

/// The account changes while VRChat is answering: the answer is nobody's, and nothing more is asked for the one that left.
#[test]
fn an_account_switch_while_an_answer_is_on_its_way_ends_the_read() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(3, 101);
    world.when("offline=true", |c| {
        let client = c.launcher_client().unwrap().client;
        orbiters_core::vrchat_api::set_test_user(&mut client.locked(), &id(77));
        c.test_vrchat_user(&id(77));
        assert!(c.view().friends_coming.is_none(), "gone at once, before the answer");
    });
    let sent = world.signs_in(&c);
    c.launcher_tick();
    let calls = list_calls(&sent);
    assert!(calls.last().unwrap().contains("offline=true") && calls.len() == 4, "{calls:?}");
    let view = c.view();
    assert!(view.friends_coming.is_none() && view.launcher.friends.is_empty() && c.launcher.lock().unwrap().reading.is_none());
}

/// The same account signed out and in again between two looks: another session, so its list is read from the start. Orbiters' yes
/// taken anew is the same session: the read goes on.
#[test]
fn a_read_that_was_cut_is_of_one_sign_in() {
    // (From the start: who is online, the two of the favourites, who is offline, the account, the two of the notifications.)
    for (signs_in_again, asked_then) in [(true, 7), (false, 4)] {
        let c = controller(Arc::new(Pretend::default()));
        let world = World::new(3, 2);
        *world.fails.lock().unwrap() = Some(("offline=true", Fails::Unreachable));
        let sent = world.signs_in(&c);
        c.launcher_tick();
        let asked = list_calls(&sent).len();
        assert_eq!(asked, 4);
        *world.fails.lock().unwrap() = None;
        if signs_in_again {
            let client = c.launcher_client().unwrap().client;
            for user in [id(77).as_str(), ME] {
                orbiters_core::vrchat_api::set_test_user(&mut client.locked(), user);
            }
        } else {
            c.test_vrchat_granted_again();
        }
        try_again(&c);
        let calls = list_calls(&sent).split_off(asked);
        assert_eq!(calls.len(), asked_then, "{signs_in_again}: {calls:?}");
        assert_eq!(calls[0].contains("offline=false"), signs_in_again);
        assert_eq!(c.view().launcher.friends.len(), 5);
    }
}

/// VRChat's messages are listened to from the first answer on: not before it, and not at all after a first page that failed, as
/// ever. One that VRChat refuses is not asked for again by the same read; the next look asks, as ever.
#[test]
fn the_live_messages_begin_with_the_first_answer() {
    let connected = |c: &Shared| c.launcher.lock().unwrap().pipeline.is_some();
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(101, 0);
    let there: Arc<Mutex<Vec<bool>>> = Arc::default();
    let note = there.clone();
    world.when("offline=false", move |c| note.lock().unwrap().push(connected(c)));
    let refused: Arc<Mutex<Vec<bool>>> = Arc::default();
    let note = refused.clone();
    world.when("/favorite/groups", |c| c.launcher_pipeline_refused(&the_pipeline(c)));
    world.when("/auth/user", move |c| note.lock().unwrap().push(connected(c)));
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(*there.lock().unwrap(), [false, true]);
    assert_eq!((refused.lock().unwrap().clone(), connected(&c)), (vec![false], false), "neither by the read's next pages nor at its end");
    assert_eq!(c.view().launcher.friends.len(), 101);
    c.launcher_tick();
    assert!(connected(&c), "the next look");
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 0);
    *world.fails.lock().unwrap() = Some(("offline=false", Fails::With(503)));
    let sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!((list_calls(&sent).len(), connected(&c)), (1, false));
}

/// The connection takes long to come up, and a friend moves before it does: nothing said so. The list is not taken as sure: the
/// mark to read it again outlives the list's coming, and that one read, when it is due as ever, has them where they are. With a
/// connection that was there within the time, no such read.
#[test]
fn what_was_missed_before_the_connection_came_up_is_read_again_once() {
    for late in [true, false] {
        let c = controller(Arc::new(Pretend::default()));
        let world = World::new(2, 101);
        let place = |n: usize| format!("{W}:{n}~region(eu)");
        world.places.lock().unwrap().insert(1, place(1));
        let moves = world.clone();
        world.when("/favorite/groups", move |_| drop(moves.places.lock().unwrap().insert(1, format!("{W}:2~region(eu)"))));
        world.when("offline=true&n=100&offset=100", move |c| {
            if late {
                let mut rt = c.launcher.lock().unwrap();
                rt.following.pipeline_down = Some(seconds_ago(35));
                rt.reading.as_mut().unwrap().online_at = Some(seconds_ago(36));
            }
            assert!(c.launcher_pipeline_says(&the_pipeline(c), true));
        });
        let sent = world.signs_in(&c);
        let published = Published::from_now(&c);
        c.launcher_tick();
        let at = |c: &Shared| match &c.view().launcher.friend(&id(1)).unwrap().whereabouts {
            Whereabouts::World(p) => p.instance_id.clone(),
            other => format!("{other:?}"),
        };
        let one_read = list_calls(&sent).len();
        assert_eq!(one_read, 1 + 2 + 2 + 1 + 2);
        assert_eq!((at(&c).starts_with("1~"), c.launcher.lock().unwrap().resync.load(Ordering::Acquire)), (true, late), "as it was read; and known to be unsure or not");
        // Not sooner than ever: five minutes after the last read.
        c.launcher_tick();
        assert_eq!(list_calls(&sent).len(), one_read);
        c.launcher.lock().unwrap().loaded_at = Some(seconds_ago(301));
        c.launcher_tick();
        assert_eq!(list_calls(&sent).len(), if late { 2 * one_read } else { one_read });
        assert_eq!(at(&c).starts_with("2~"), late);
        c.launcher.lock().unwrap().loaded_at = Some(seconds_ago(301));
        c.launcher_tick();
        assert_eq!(list_calls(&sent).len(), if late { 2 * one_read } else { one_read }, "once");
        let events = published.arrivals(1).1;
        assert_eq!(events, if late { vec![orbiters_core::friend_journal::Kind::Moved] } else { vec![] });
    }
}

/// VRChat says "too many requests" or that it is out of service: the connection that comes up meanwhile does not bring the next
/// try forward. With no answer at all it does: that was the network, and it is back.
#[test]
fn a_connection_brings_forward_only_a_try_the_network_put_off() {
    for (fails, at_once) in [(Fails::With(429), false), (Fails::With(503), false), (Fails::Unreachable, true)] {
        let c = controller(Arc::new(Pretend::default()));
        let world = World::new(2, 1);
        *world.fails.lock().unwrap() = Some(("offline=true", fails));
        let sent = world.signs_in(&c);
        c.launcher_tick();
        assert_eq!(list_calls(&sent).len(), 4, "{fails:?}");
        c.launcher_pipeline_says(&the_pipeline(&c), true);
        let wait = c.launcher.lock().unwrap().retry_at.unwrap().saturating_duration_since(Instant::now());
        assert_eq!(wait.is_zero(), at_once, "{fails:?}: {wait:?}");
        *world.fails.lock().unwrap() = None;
        c.launcher_tick();
        assert_eq!(list_calls(&sent).len(), if at_once { 8 } else { 4 }, "{fails:?}");
        if !at_once {
            c.launcher_client().unwrap().client.locked().forget_waits();
            try_again(&c);
        }
        // Seven requests make the whole list, and one failed: what was in is not asked for again. (From the start again, as before
        // this, it was two and then seven.)
        assert_eq!(list_calls(&sent).len(), 8, "{fails:?}");
        assert_eq!(c.view().launcher.friends.len(), 3);
    }
}

/// The app quits while the list is read: nothing more is asked, and the connection the read opened closes.
#[test]
fn quitting_ends_the_read() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(2, 1);
    let connection: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::default();
    let note = connection.clone();
    world.when("/favorite/groups", move |c| {
        *note.lock().unwrap() = Some(the_pipeline(c));
        c.quitting.store(true, Ordering::Relaxed);
    });
    let sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(list_calls(&sent).len(), 2, "{:?}", list_calls(&sent));
    assert!(connection.lock().unwrap().as_ref().unwrap().load(Ordering::Acquire));
    assert!(c.launcher.lock().unwrap().reading.is_none() && c.view().launcher.friends.is_empty());
}

/// With so many friends that the pages do not each go to the window, what VRChat says of one of them still does, at once.
#[test]
fn a_word_about_one_of_very_many_friends_shows_at_once() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1_050, 201);
    type Shown = (Option<Presence>, bool, usize);
    let shown: Arc<Mutex<Option<Shown>>> = Arc::default();
    let note = shown.clone();
    world.when("offline=true&n=100&offset=100", move |c| {
        says(c, &message("friend-offline", 5));
        says(c, &message("friend-delete", 6));
        let view = c.view();
        *note.lock().unwrap() = Some((coming(&view, 5).map(|f| f.presence), coming(&view, 6).is_none(), view.friends_coming.as_ref().unwrap().friends.len()));
    });
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(*shown.lock().unwrap(), Some((Some(Presence::Offline), true, 1_049)), "and the page of the offline ones, asked for a moment ago, waits");
    assert_eq!(c.view().launcher.friends.len(), 1_250);
}

/// Nobody online: that is known with the first page, and says so (that the rest is still being read), rather than nothing.
#[test]
fn an_empty_first_page_is_news_too() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(0, 2);
    let there: Arc<Mutex<Option<usize>>> = Arc::default();
    let note = there.clone();
    world.when("/favorite/groups", move |c| {
        says(c, &message("friend-online", 1));
        *note.lock().unwrap() = c.view().friends_coming.as_ref().map(|f| f.friends.len());
    });
    let _sent = world.signs_in(&c);
    c.launcher_tick();
    assert_eq!(*there.lock().unwrap(), Some(1));
}

/// Another account's copy was on show before this one signed in: what is written there of someone (the note above all) is not this
/// account's to see, in no window, neither while it is read nor after. Nor is a window that was open on them.
#[test]
fn nothing_of_a_copys_people_is_shown_to_the_account_that_signs_in() {
    const NOTE: &str = "owes the copy's owner a drink";
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(1, 2);
    *world.fails.lock().unwrap() = Some(("offline=true", Fails::With(503)));
    let while_read: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = while_read.clone();
    world.when("/profile/", move |c| note.lock().unwrap().push(format!("{:?}", c.view().launcher.profile)));
    let _sent = world.signs_in(&c);
    c.update(|s| {
        let of_the_copy = |n| orbiters_core::launcher::Friend { note: NOTE.into(), ..launcher_feed::friend(&person(n, true), true).unwrap() };
        s.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: true, account: id(99) };
        s.launcher.friends = vec![of_the_copy(1), of_the_copy(2)];
        s.launcher.profile = Some(orbiters_core::launcher::Profile { friend: of_the_copy(2), ..Default::default() });
    });
    c.launcher_tick();
    let view = c.view();
    assert!(view.friends_coming.is_some() && coming(&view, 1).is_none(), "friend 1's page is still to come");
    assert!(view.launcher.profile.is_none(), "the copy's own window");
    assert!(view.friend_of(ME, &id(1)).is_none() && view.friend_of(ME, &id(0)).is_some());
    c.launcher_do(by_me(Action::OpenPerson { id: id(1), name: "Friend 1".into() }));
    let whole = format!("{:?}", c.view().launcher.profile);
    let while_read = while_read.lock().unwrap().clone();
    assert!(while_read.len() == 1 && while_read[0].contains("loading: true") && while_read[0].contains(&id(1)), "{while_read:?}");
    assert!(whole.contains(&id(1)) && whole.contains("loading: false"), "{whole}");
    assert!(!while_read[0].contains(NOTE) && !whole.contains(NOTE));
}

/// An invite request or a boop that waits its turn goes only while they are still a friend: known to be none by then, it is
/// dropped. Gone offline alone is no reason, and neither is a list they are not in yet.
#[test]
fn a_press_that_waits_is_dropped_for_someone_who_is_no_friend_any_more() {
    let c = controller(Arc::new(Pretend::default()));
    let world = World::new(3, 1);
    *world.fails.lock().unwrap() = Some(("offline=true", Fails::With(503)));
    let sent = world.signs_in(&c);
    c.launcher_tick();
    let (zero, one, three) = (id(0), id(1), id(3));
    let (offline, lost, not_in_yet) = (c.launcher_still_friend(ME, &zero), c.launcher_still_friend(ME, &one), c.launcher_still_friend(ME, &three));
    assert!(offline() && lost() && not_in_yet());
    says(&c, &message("friend-offline", 0));
    says(&c, &message("friend-delete", 1));
    says(&c, &message("friend-delete", 3));
    assert_eq!((offline(), lost(), not_in_yet()), (true, false, true));
    let client = c.launcher_client().unwrap().client;
    let before = list_calls(&sent).len();
    assert!(matches!(sent_if(&client, ME, &lost, |c| c.boop(&one, None)), Err(Unsent::Dropped)));
    assert!(matches!(sent_if(&client, "usr_other", &offline, |c| c.boop(&zero, None)), Err(Unsent::Changed)));
    assert_eq!(list_calls(&sent).len(), before, "nothing left");
    assert!(sent_if(&client, ME, &offline, |c| c.boop(&zero, None)).is_ok());
    assert_eq!(list_calls(&sent).len(), before + 1);
}
