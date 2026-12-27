//! A list read page by page: what is shown of it meanwhile, what the live messages change, and what a cut costs. Made-up people,
//! made-up times; nothing is asked of anyone.
use super::*;
use serde_json::json;
use std::time::Duration;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
const W: &str = "wrld_00000000-0000-4000-8000-0000000000aa";

fn id(n: usize) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}
fn world(n: u32) -> String {
    format!("{W}:{n}~region(eu)")
}
fn person(n: usize, location: &str) -> Value {
    json!({"id": id(n), "displayName": format!("Friend {n}"), "status": "active", "location": location, "platform": "standalonewindows", "tags": []})
}
fn message(kind: &str, n: usize, location: Option<&str>) -> String {
    let mut content = json!({"userId": id(n), "user": person(n, "")});
    if let Some(l) = location {
        content["location"] = json!(l);
    }
    json!({"type": kind, "content": content.to_string()}).to_string()
}
fn nobody(_: &str) -> Option<Friend> {
    None
}

/// A read whose times are said in seconds.
struct Told {
    start: Instant,
    r: Reading,
}
impl Told {
    fn new() -> Self {
        let start = Instant::now();
        Told { start, r: Reading::new() }
    }
    fn at(&self, s: f64) -> Instant {
        self.start + Duration::from_secs_f64(s)
    }
    /// The next thing asked is `step`, asked at `s`, and this is its answer.
    fn takes(&mut self, step: Step, s: f64, answer: Answer) {
        assert_eq!(self.r.next(), Some(step));
        let at = self.at(s);
        self.r.takes(step, at, answer);
    }
    fn page(&mut self, offline: bool, page: usize, s: f64, people: Vec<Value>) {
        self.takes(Step::Friends { offline, page }, s, Answer::Items(people));
    }
    fn favourites(&mut self, s: f64, members: Value) {
        self.takes(Step::FavouriteGroups, s, Answer::One(json!([{"name": "group_0", "displayName": "best", "type": "friend"}])));
        self.takes(Step::Favourites, s, Answer::One(members));
    }
    /// The account's word on these, then no notification.
    fn ends(&mut self, s: f64, online: &[usize], offline: &[usize]) {
        let ids = |of: &[usize]| of.iter().map(|n| id(*n)).collect::<Vec<_>>();
        self.takes(Step::Account, s, Answer::One(json!({"id": ME, "displayName": "Me", "status": "ask me", "onlineFriends": ids(online), "offlineFriends": ids(offline)})));
        self.takes(Step::Notifications, s, Answer::Items(vec![]));
        self.takes(Step::NotificationsV2, s, Answer::Items(vec![]));
        assert_eq!(self.r.next(), None);
    }
    fn hears(&mut self, s: f64, text: &str) {
        let at = self.at(s);
        self.r.hears(at, 1_000 + s as i64, text);
    }
    /// Everyone, where these were known before.
    fn whole(&self, before: &[Friend]) -> Whole {
        self.r.whole(&|id| before.iter().find(|f| f.id == id).cloned())
    }
}

fn of(friends: &[Friend], n: usize) -> Option<&Friend> {
    friends.iter().find(|f| f.id == id(n))
}
fn place(f: &Friend) -> String {
    match &f.whereabouts {
        Whereabouts::World(p) => p.instance_id.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn the_order_is_online_first_and_each_thing_is_asked_once() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, (0..100).map(|n| person(n, "private")).collect());
    t.page(false, 1, 1.0, vec![person(100, "private")]);
    t.favourites(2.0, json!([]));
    t.page(true, 0, 3.0, (200..300).map(|n| person(n, "offline")).collect());
    t.page(true, 1, 4.0, vec![]);
    t.ends(5.0, &[], &[]);
    let whole = t.whole(&[]);
    assert_eq!((whole.state.friends.len(), whole.state.online_counts()), (201, (101, 0)));
    assert_eq!(whole.state.source, Source::SignedIn { user_id: ME.into(), name: "Me".into() });
}

#[test]
fn a_message_wins_over_a_page_asked_before_it_and_loses_to_one_asked_after() {
    let mut t = Told::new();
    // Asked at 1.0, answered later: 1 moved meanwhile (1.2), 2 went offline (1.3); what came at 0.5 is in the page already.
    t.hears(0.5, &message("friend-location", 1, Some(&world(7))));
    t.hears(1.2, &message("friend-location", 1, Some(&world(9))));
    t.hears(1.3, &message("friend-offline", 2, None));
    t.hears(0.6, &message("friend-offline", 3, None));
    t.page(false, 0, 1.0, vec![person(1, &world(8)), person(2, &world(8)), person(3, &world(8))]);
    let (friends, ..) = t.r.coming(&nobody);
    assert!(place(of(&friends, 1).unwrap()).starts_with("9~"), "the move after the page was asked for");
    assert_eq!(of(&friends, 2).unwrap().presence, Presence::Offline);
    assert_eq!(of(&friends, 3).unwrap().presence, Presence::InGame, "the page knows better than what came before it");
    // The same in the list itself.
    t.favourites(2.0, json!([]));
    t.page(true, 0, 3.0, vec![]);
    t.ends(4.0, &[1, 3], &[2]);
    let whole = t.whole(&[]).state;
    assert!(place(whole.friend(&id(1)).unwrap()).starts_with("9~"));
    assert_eq!((whole.friend(&id(2)).unwrap().presence, whole.friend(&id(3)).unwrap().presence), (Presence::Offline, Presence::InGame));
}

#[test]
fn someone_who_comes_online_between_the_two_kinds_of_pages_is_there_and_online() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private")]);
    t.favourites(1.0, json!([]));
    // 2 is offline still when the online ones are asked for, online when the offline ones are: on no page.
    t.hears(1.5, &message("friend-online", 2, Some(&world(4))));
    t.page(true, 0, 2.0, vec![person(3, "offline")]);
    assert_eq!(of(&t.r.coming(&nobody).0, 2).map(|f| f.presence), Some(Presence::InGame));
    t.ends(3.0, &[1, 2], &[3]);
    let whole = t.whole(&[]).state;
    assert!(place(whole.friend(&id(2)).unwrap()).starts_with("4~"));
}

#[test]
fn a_friend_lost_or_made_while_pages_come_is_lost_or_made() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private"), person(2, "private")]);
    t.hears(0.5, &message("friend-delete", 1, None));
    t.hears(0.6, &message("friend-add", 9, None));
    let (friends, _, gone, _) = t.r.coming(&nobody);
    assert_eq!(gone, [id(1)]);
    assert!(of(&friends, 1).is_none() && of(&friends, 9).is_some());
    t.favourites(1.0, json!([]));
    t.page(true, 0, 2.0, vec![]);
    t.ends(3.0, &[2], &[9]);
    let before: Vec<Friend> = [1, 2].iter().map(|n| launcher_feed::friend(&person(*n, "private"), true).unwrap()).collect();
    let whole = t.whole(&before);
    assert!(whole.state.friend(&id(1)).is_none(), "the one before does not bring them back");
    assert_eq!(whole.state.friends.len(), 2);
}

/// Between two pages someone goes online: everyone after them moves up one, and one friend is on neither page. They left nobody:
/// whoever the account itself lists is a friend, in the section it says, each time it is read, known here before or not.
#[test]
fn a_friend_no_page_gave_but_the_account_still_lists_stays() {
    let before: Vec<Friend> = [1, 2, 3].iter().map(|n| launcher_feed::friend(&person(*n, &world(5)), true).unwrap()).collect();
    for _ in 0..2 {
        let mut t = Told::new();
        t.page(false, 0, 0.0, vec![person(1, "private")]);
        t.favourites(1.0, json!([{"type": "friend", "favoriteId": id(2), "tags": ["group_0"]}]));
        t.page(true, 0, 2.0, vec![]);
        t.ends(3.0, &[1, 4], &[2]);
        let whole = t.whole(&before);
        let two = whole.state.friend(&id(2)).expect("still a friend by the account's own lists");
        assert_eq!((two.presence, &two.whereabouts, two.favourite_groups.len(), two.name.as_str()), (Presence::Offline, &Whereabouts::Offline, 1, "Friend 2"), "where the account says they are, not where they were");
        assert!(whole.state.friend(&id(4)).is_none(), "nobody can name them: no row and no count");
        let four = whole.state.member(&id(4)).expect("a friend all the same");
        assert_eq!((four.name.as_str(), four.presence, &four.whereabouts, four.only_listed), ("", Presence::InGame, &Whereabouts::Unknown, true));
        assert!(of(&t.r.coming(&nobody).0, 4).is_none() && matches!(t.r.now(&id(4), &nobody), Now::Not), "nor among those who are in so far");
        // A message that does not say who they are changes nothing of that; one that does gives them their row.
        t.hears(6.0, &json!({"type": "friend-online", "content": json!({"userId": id(4), "location": "private"}).to_string()}).to_string());
        assert!(matches!(t.r.now(&id(4), &nobody), Now::Not) && t.whole(&before).state.unnamed.len() == 1);
        t.hears(6.5, &message("friend-update", 4, None));
        assert!(matches!(t.r.now(&id(4), &nobody), Now::In(..)));
        let named = t.whole(&before).state;
        assert!(named.friend(&id(4)).is_some_and(|f| !f.name.is_empty()) && named.unnamed.is_empty());
        assert!(whole.state.friend(&id(3)).is_none(), "in no list and on no page: a friend no more");
    }
}

/// A word about someone who is no friend any more may come late: that does not make them one again. Only a "friend added" does.
#[test]
fn a_late_word_does_not_bring_back_a_friend_who_was_lost() {
    for (late, back) in [("friend-update", false), ("friend-location", false), ("friend-offline", false), ("friend-add", true)] {
        let mut t = Told::new();
        t.page(false, 0, 0.0, vec![person(1, "private"), person(2, "private")]);
        t.hears(0.5, &message("friend-delete", 1, None));
        t.hears(0.6, &message(late, 1, Some(&world(3))));
        let (friends, _, gone, _) = t.r.coming(&nobody);
        assert_eq!((of(&friends, 1).is_some(), gone.is_empty()), (back, back), "{late}");
        assert_eq!(matches!(t.r.now(&id(1), &nobody), Now::In(..)), back, "{late}: alone as among all");
        t.favourites(1.0, json!([]));
        t.page(true, 0, 2.0, vec![]);
        t.ends(3.0, &[2], &[]);
        assert_eq!(t.whole(&[]).state.friend(&id(1)).is_some(), back, "{late}");
    }
}

/// Who someone is, said before their page is in, says nothing of where they are: they are not in yet.
#[test]
fn who_someone_is_does_not_put_them_in() {
    let known = |id: &str| (id == self::id(5)).then(|| launcher_feed::friend(&person(5, &world(1)), true).unwrap());
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private")]);
    t.hears(0.5, &message("friend-update", 5, None));
    let (friends, _, gone, _) = t.r.coming(&known);
    assert!(of(&friends, 5).is_none() && gone.is_empty(), "nor where they were known to be before");
    assert!(matches!(t.r.now(&id(5), &known), Now::Not));
}

#[test]
fn the_accounts_own_word_says_the_section_as_before() {
    let mut t = Told::new();
    // Their page says nothing of where they are: on the website, by the page alone.
    t.page(false, 0, 0.0, vec![person(1, "")]);
    assert_eq!(t.r.coming(&nobody).0[0].presence, Presence::Website);
    t.favourites(1.0, json!([]));
    t.page(true, 0, 2.0, vec![]);
    t.ends(3.0, &[1], &[]);
    assert_eq!(t.whole(&[]).state.friends[0].presence, Presence::InGame);
}

#[test]
fn messages_that_broke_off_give_way_to_the_accounts_newer_word() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private"), person(2, "private")]);
    t.hears(0.5, &message("friend-location", 1, Some(&world(3))));
    let at = t.at(0.7);
    t.r.broke(at);
    t.hears(1.5, &message("friend-location", 2, Some(&world(4))));
    // A later break says nothing against what came before the first one.
    t.favourites(2.0, json!([]));
    t.page(true, 0, 2.5, vec![]);
    t.ends(3.0, &[2], &[1]);
    let at = t.at(4.0);
    t.r.broke(at);
    let whole = t.whole(&[]).state;
    let one = whole.friend(&id(1)).unwrap();
    assert_eq!((one.presence, &one.whereabouts), (Presence::Offline, &Whereabouts::Offline), "they left while nothing was heard");
    assert!(place(whole.friend(&id(2)).unwrap()).starts_with("4~"));
}

/// The same break, where the account's word does not say otherwise: the last place heard of is newer than the page's, and stays.
/// Someone it says is in the game after they were heard to leave it is somewhere, and nobody knows where.
#[test]
fn a_break_does_not_bring_back_an_older_place() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, &world(2)), person(2, &world(2)), person(3, &world(2))]);
    t.hears(0.5, &message("friend-location", 1, Some(&world(3))));
    t.hears(0.5, &message("friend-offline", 2, None));
    t.hears(0.5, &message("friend-delete", 3, None));
    let at = t.at(0.7);
    t.r.broke(at);
    t.favourites(2.0, json!([]));
    t.page(true, 0, 2.5, vec![]);
    t.ends(3.0, &[1, 2, 3], &[]);
    let whole = t.whole(&[]).state;
    assert!(place(whole.friend(&id(1)).unwrap()).starts_with("3~"));
    for n in [2, 3] {
        let f = whole.friend(&id(n)).unwrap();
        assert_eq!((f.presence, &f.whereabouts, f.only_listed), (Presence::InGame, &Whereabouts::Unknown, true), "{n}: not in {}", world(2));
    }
}

#[test]
fn a_cut_keeps_the_pages_and_asks_again_only_who_is_online_when_it_was_long() {
    let full = |from: usize, l: &str| (from..from + 100).map(|n| person(n, l)).collect::<Vec<_>>();
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private"), person(2, "private"), person(3, "private")]);
    t.favourites(1.0, json!([]));
    t.page(true, 0, 2.0, full(1000, "offline"));
    t.page(true, 1, 3.0, full(1100, "offline"));
    // A short one: the very next page.
    let at = t.at(8.0);
    t.r.resumes(at, true);
    assert_eq!(t.r.next(), Some(Step::Friends { offline: true, page: 2 }));
    // A long one: the online page, then on from there.
    let at = t.at(60.0);
    t.r.resumes(at, false);
    // 2 went offline and 3 stopped being a friend while nothing was heard; 1100 came online.
    t.page(false, 0, 60.0, vec![person(1, &world(2)), person(1100, "private")]);
    assert_eq!(t.r.next(), Some(Step::Friends { offline: true, page: 2 }), "the favourites and the two pages are in");
    assert_eq!(t.r.coming(&nobody).0.len(), 203);
    t.page(true, 2, 61.0, vec![]);
    t.ends(62.0, &[1, 1100], &std::iter::once(2).chain(1000..1100).chain(1101..1200).collect::<Vec<_>>());
    let whole = t.whole(&[]).state;
    assert_eq!(whole.online_counts(), (2, 0));
    assert_eq!(whole.friend(&id(2)).unwrap().presence, Presence::Offline);
    assert!(whole.friend(&id(3)).is_none(), "in no list of the account's any more");
    assert_eq!(whole.friends.len(), 202);
    assert!(t.r.good());
}

/// Cut again on the way through who is online, after a first long cut in the middle of the offline pages: what was in then is
/// still not asked for again.
#[test]
fn a_second_long_cut_goes_on_from_where_the_first_was() {
    let full = |from: usize, l: &str| (from..from + 100).map(|n| person(n, l)).collect::<Vec<_>>();
    let mut t = Told::new();
    t.page(false, 0, 0.0, full(0, "private"));
    t.page(false, 1, 1.0, vec![person(100, "private")]);
    t.favourites(2.0, json!([]));
    t.page(true, 0, 3.0, full(1000, "offline"));
    t.page(true, 1, 4.0, full(1100, "offline"));
    let at = t.at(40.0);
    t.r.resumes(at, false);
    t.page(false, 0, 40.0, full(0, "private"));
    let at = t.at(80.0);
    t.r.resumes(at, false);
    t.page(false, 0, 80.0, full(0, "private"));
    t.page(false, 1, 81.0, vec![person(100, "private")]);
    t.page(true, 2, 82.0, vec![]);
    t.ends(83.0, &(0..101).collect::<Vec<_>>(), &(1000..1200).collect::<Vec<_>>());
    assert_eq!(t.whole(&[]).state.friends.len(), 301);
}

#[test]
fn a_cut_at_the_accounts_own_answer_asks_it_again_last() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private")]);
    t.favourites(1.0, json!([]));
    t.page(true, 0, 2.0, vec![]);
    let at = t.at(50.0);
    t.r.resumes(at, false);
    t.page(false, 0, 50.0, vec![]);
    t.ends(51.0, &[], &[1]);
    assert_eq!(t.whole(&[]).state.friends[0].presence, Presence::Offline);
}

#[test]
fn an_invite_that_comes_while_the_rest_is_read_is_in_the_list_once() {
    let invite = |n: usize| json!({"id": format!("not_{n}"), "type": "invite", "senderUserId": id(1), "senderUsername": "Friend 1", "created_at": "2026-11-18T09:00:00Z", "details": {"worldId": world(1), "worldName": "Lounge"}});
    let said = |v: Value| json!({"type": "notification", "content": v.to_string()}).to_string();
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private")]);
    t.favourites(1.0, json!([]));
    t.page(true, 0, 2.0, vec![]);
    t.hears(2.5, &said(invite(1)));
    t.takes(Step::Account, 3.0, Answer::One(json!({"id": ME, "displayName": "Me", "onlineFriends": [id(1)]})));
    t.takes(Step::Notifications, 4.0, Answer::Items(vec![invite(1), invite(3)]));
    t.hears(4.5, &said(invite(2)));
    t.hears(4.6, &json!({"type": "hide-notification", "content": "not_3"}).to_string());
    t.takes(Step::NotificationsV2, 5.0, Answer::Items(vec![]));
    let mut ids: Vec<String> = t.whole(&[]).state.invites.into_iter().map(|i| i.id).collect();
    ids.sort();
    assert_eq!(ids, ["not_1", "not_2"]);
}

fn coming(t: &Told) -> Coming {
    let (friends, _, gone, favourites) = t.r.coming(&nobody);
    Coming { user_id: ME.into(), name: "Me".into(), friends, gone, favourites, possible: Possible { boop: true, request_invite: true, ..Default::default() }, ..Default::default() }
}

#[test]
fn over_nobodys_list_those_who_are_in_show_as_the_accounts() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private"), person(2, "offline")]);
    let shown = LauncherState { possible: Possible { play: true, ..Default::default() }, ..Default::default() };
    let list = coming(&t).over(&shown).unwrap();
    assert_eq!(list.source, Source::SignedIn { user_id: ME.into(), name: "Me".into() });
    assert!(list.possible.boop && list.possible.play && list.loading);
    assert_eq!(list.online_counts(), (1, 1));
    assert!(matches!(list.behind, Some(Behind { why: BehindWhy::Connecting, .. })));
    let failed = Coming { failed: Some("no answer".into()), ..coming(&t) }.over(&shown).unwrap();
    assert!(!failed.loading && failed.behind.unwrap().loud());
}

#[test]
fn over_the_list_kept_from_before_nobody_leaves_it_or_goes_offline_for_not_being_in_yet() {
    let known = |n: usize| Friend { favourite_groups: vec!["group_0".into()], ..launcher_feed::friend(&person(n, &world(1)), true).unwrap() };
    let mut shown = LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, kept: Some(5), friends: vec![known(1), known(2), known(3)], ..Default::default() };
    launcher_feed::regroup(&mut shown, &[("group_0".into(), "best".into())]);
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, &world(2)), person(4, "private")]);
    t.hears(0.5, &message("friend-delete", 3, None));
    let list = coming(&t).over(&shown).unwrap();
    assert!(place(list.friend(&id(1)).unwrap()).starts_with("2~"), "as they are now");
    assert_eq!(list.friend(&id(1)).unwrap().favourite_groups, ["group_0"], "the favourites are not in yet: as they were");
    assert_eq!(list.friend(&id(2)), shown.friend(&id(2)), "not in yet: as they were known");
    assert!(list.friend(&id(3)).is_none() && list.friend(&id(4)).is_some());
    assert_eq!((list.kept, list.groups[0].name.as_str()), (Some(5), "best"));
    // Another account's list is never mixed with it.
    shown.source = Source::SignedIn { user_id: id(77), name: String::new() };
    assert!(coming(&t).over(&shown).is_none());
}

/// Over a copy another tool left on this computer, nothing of the copy's is the account's: its people and what is written of them,
/// its emojis.
#[test]
fn nothing_of_a_copy_shows_under_the_account() {
    let mut t = Told::new();
    t.page(false, 0, 0.0, vec![person(1, "private")]);
    let of_the_copy = |n: usize| Friend { note: "the copy's own note".into(), ..launcher_feed::friend(&person(n, "private"), true).unwrap() };
    let emoji = crate::launcher::BoopEmoji { id: "inv_copy".into(), picture: String::new(), glyph: String::new() };
    let copy = LauncherState {
        source: Source::Database { app: crate::launcher::DatabaseApp::Vrcx, read_at: 0, following: true, account: id(99) },
        friends: vec![of_the_copy(1), of_the_copy(2)],
        me: Some(of_the_copy(99)),
        boop_emojis: vec![emoji],
        ..Default::default()
    };
    let list = coming(&t).over(&copy).unwrap();
    assert_eq!(list.friends.iter().map(|f| (f.id.clone(), f.note.as_str())).collect::<Vec<_>>(), [(id(1), "")]);
    assert!(list.me.is_none() && list.boop_emojis.is_empty());
    let c = coming(&t);
    assert!(c.knows(&id(1)) && !c.knows(&id(2)));
}
