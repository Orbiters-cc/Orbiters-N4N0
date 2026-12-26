use super::*;
use crate::launcher::{Boop, InstanceAccess, Invite, Place};

const ME: &str = "usr_00000000-0000-4000-8000-00000000000f";

fn id(n: u8) -> String {
    format!("usr_00000000-0000-4000-8000-0000000000{n:02x}")
}

fn place(world: &str) -> Whereabouts {
    Whereabouts::World(Place { world_id: format!("wrld_{world}"), world_name: format!("World {world}"), world_picture: String::new(), instance_id: "1~region(eu)".into(), access: InstanceAccess::Public, region: "eu".into() })
}

fn friend(n: u8, w: Whereabouts) -> Friend {
    let presence = match w {
        Whereabouts::Offline => Presence::Offline,
        Whereabouts::Website => Presence::Website,
        _ => Presence::InGame,
    };
    let status = if presence == Presence::Offline { Status::Offline } else { Status::Active };
    Friend { id: id(n), name: format!("Friend {n}"), status, presence, whereabouts: w, ..Default::default() }
}

fn list(friends: Vec<Friend>) -> LauncherState {
    let mut list = LauncherState { friends, ..Default::default() };
    list.set_unnamed_apart();
    list
}

fn store() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(hs::SCHEMA).unwrap();
    c
}

#[test]
fn the_first_list_is_no_change_and_each_change_is_said_once() {
    let mut o = Observer::default();
    assert!(o.observe(ME, &list(vec![friend(1, Whereabouts::Offline), friend(2, place("a"))]), 0).is_empty());
    let on = o.observe(ME, &list(vec![friend(1, Whereabouts::Private), friend(2, place("a"))]), 1_000);
    assert_eq!(on.len(), 1);
    assert_eq!((on[0].kind, on[0].a.as_str(), on[0].at), (Kind::Online, "private", 1_000));
    assert!(o.observe(ME, &list(vec![friend(1, Whereabouts::Private), friend(2, place("a"))]), 2_000).is_empty());
    // Between two worlds is the time of leaving the first.
    assert!(o.observe(ME, &list(vec![friend(1, Whereabouts::Private), friend(2, Whereabouts::Traveling)]), 61_000).is_empty());
    let moved = o.observe(ME, &list(vec![friend(1, Whereabouts::Private), friend(2, place("b"))]), 90_000);
    assert_eq!(moved, vec![Event { a: "wrld_b:1~region(eu)".into(), b: "World b".into(), was_a: "wrld_a:1~region(eu)".into(), seconds: 61, ..Event::new(&id(2), "Friend 2", 90_000, Kind::Moved) }]);
    let off = o.observe(ME, &list(vec![friend(1, Whereabouts::Private), friend(2, Whereabouts::Offline)]), 120_000);
    assert_eq!((off.len(), off[0].kind, off[0].seconds, off[0].a.as_str()), (1, Kind::Offline, 30, "wrld_b:1~region(eu)"));
}

#[test]
fn a_list_that_stopped_following_vrchat_starts_anew() {
    let mut o = Observer::default();
    o.observe(ME, &list(vec![friend(1, Whereabouts::Offline)]), 0);
    o.reset();
    assert!(o.observe(ME, &list(vec![friend(1, Whereabouts::Private)]), 1_000).is_empty(), "nobody saw them come online");
    // Another account's list is no change of this one's.
    assert!(o.observe(&id(9), &list(vec![friend(1, Whereabouts::Offline)]), 2_000).is_empty());
}

#[test]
fn status_changes_carry_what_was_before() {
    let mut o = Observer::default();
    let mut f = friend(1, Whereabouts::Website);
    f.status_text = "hi".into();
    o.observe(ME, &list(vec![f.clone()]), 0);
    f.status = Status::Busy;
    let e = o.observe(ME, &list(vec![f.clone()]), 5);
    assert_eq!((e[0].kind, e[0].a.as_str(), e[0].b.as_str(), e[0].was_a.as_str(), e[0].was_b.as_str()), (Kind::Status, "busy", "hi", "active", "hi"));
    // Going offline is said by itself, not as a status.
    let gone = o.observe(ME, &list(vec![friend(1, Whereabouts::Offline)]), 9);
    assert!(gone.iter().all(|e| e.kind != Kind::Status));
}

#[test]
fn a_friend_is_added_or_removed_only_when_it_lasts() {
    let mut o = Observer::default();
    let (one, two) = (friend(1, Whereabouts::Offline), friend(2, Whereabouts::Offline));
    o.observe(ME, &list(vec![one.clone(), two.clone()]), 0);
    assert!(o.observe(ME, &list(vec![one.clone()]), 1_000).is_empty());
    assert!(o.observe(ME, &list(vec![one.clone(), two.clone()]), 60_000).is_empty(), "back within two minutes");
    o.observe(ME, &list(vec![one.clone()]), 100_000);
    let gone = o.observe(ME, &list(vec![one.clone()]), 230_000);
    assert_eq!((gone.len(), gone[0].kind, gone[0].at), (1, Kind::Removed, 100_000));
    o.observe(ME, &list(vec![one.clone(), two.clone()]), 300_000);
    let back = o.observe(ME, &list(vec![one.clone(), two]), 430_000);
    assert_eq!((back.len(), back[0].kind, back[0].at), (1, Kind::Added, 300_000));
    // Many at once is the list's doing.
    let many: Vec<Friend> = std::iter::once(one.clone()).chain((10..20).map(|n| friend(n, Whereabouts::Offline))).collect();
    o.observe(ME, &list(many.clone()), 500_000);
    assert!(o.observe(ME, &list(many), 900_000).iter().all(|e| e.kind != Kind::Added));
    o.observe(ME, &list(vec![one.clone()]), 1_000_000);
    assert!(o.observe(ME, &list(vec![one]), 1_900_000).iter().all(|e| e.kind != Kind::Removed));
}

#[test]
fn notices_are_taken_once_with_vrchats_own_time() {
    let mut o = Observer::default();
    let mut l = list(vec![friend(1, Whereabouts::Offline)]);
    l.invites.push(Invite { id: "not_1".into(), kind: InviteKind::Request, from_id: id(1), from_name: "Friend 1".into(), from_icon: String::new(), place: None, message: "please".into(), received_at: 50, photo: None });
    l.boops.push(Boop { id: "not_2".into(), from_id: id(1), from_name: "Friend 1".into(), from_icon: String::new(), emoji: None, received_at: 51 });
    let e = o.observe(ME, &l, 90_000);
    assert_eq!(e.iter().map(|e| (e.kind, e.at, e.a.as_str())).collect::<Vec<_>>(), [(Kind::Request, 50_000, "not_1"), (Kind::Boop, 51_000, "not_2")]);
    o.reset();
    assert!(o.observe(ME, &l, 91_000).is_empty());
}

#[test]
fn rows_are_kept_once_and_for_thirty_days() {
    let mut c = store();
    let old = Event::new(&id(1), "a", 1_000, Kind::Online);
    assert_eq!(keep(&mut c, &[old.clone(), old.clone(), Event::new("not an id", "a", 1_000, Kind::Online)], 2_000).unwrap(), 1);
    assert_eq!(after(&c, 0, 10).unwrap(), vec![(1, Some(old))]);
    assert!(any(&c, &id(1), Kind::Online, 1_000, 1_000).unwrap() && !any(&c, &id(1), Kind::Offline, 0, 9_000).unwrap());
    keep(&mut c, &[Event::new(&id(1), "a", KEPT_MS + 5_000, Kind::Offline)], KEPT_MS + 5_000).unwrap();
    assert_eq!(after(&c, 0, 10).unwrap().len(), 1, "the row of thirty days ago went");
    let newest = last(&c);
    // A later version's kind counts as seen and is not guessed at.
    c.execute("INSERT INTO friend_events (user_idx, at, kind) VALUES (1, 9, 99)", []).unwrap();
    assert_eq!(after(&c, newest, 10).unwrap(), vec![(newest + 1, None)]);
}

#[test]
fn nothing_is_kept_when_nobody_would_read_it() {
    let c = store();
    assert!(!wanted(&c, false) && wanted(&c, true));
    c.execute_batch("CREATE TABLE device_stream (x)").unwrap();
    assert!(wanted(&c, false));
}

/// A friend no page of the list gave, whom the account lists: neither lost nor made, and no move, for as long as it takes.
#[test]
fn a_friend_known_only_to_be_one_is_no_news() {
    let mut o = Observer::default();
    let (one, two) = (friend(1, place("a")), friend(2, place("b")));
    let listed = |n: u8, known: Option<Friend>| crate::launcher_feed::listed_only(&id(n), "online", known);
    // 3 was on no page of the very first list either: not known at all.
    o.observe(ME, &list(vec![one.clone(), two.clone(), listed(3, None)]), 0);
    for at in [60_000, 200_000, 900_000] {
        assert_eq!(o.observe(ME, &list(vec![one.clone(), listed(2, Some(two.clone())), listed(3, None)]), at), []);
    }
    assert_eq!(o.observe(ME, &list(vec![one.clone(), two.clone(), friend(3, place("c"))]), 1_000_000), [], "where they were all along");
    // Off the game by the account's own word: that is said.
    let left = o.observe(ME, &list(vec![one.clone(), crate::launcher_feed::listed_only(&id(2), "offline", Some(two)), friend(3, place("c"))]), 1_100_000);
    assert_eq!(left.iter().map(|e| (e.user_id.clone(), e.kind)).collect::<Vec<_>>(), [(id(2), Kind::Offline)]);
    // A new friend is told of once it is known who they are.
    let two = friend(2, Whereabouts::Offline);
    let with = |four: Friend| list(vec![one.clone(), two.clone(), friend(3, place("c")), four]);
    o.observe(ME, &with(listed(4, None)), 1_200_000);
    assert_eq!(o.observe(ME, &with(listed(4, None)), 1_500_000), []);
    let new = o.observe(ME, &with(friend(4, place("d"))), 1_600_000);
    assert_eq!(new.iter().map(|e| (e.name.as_str(), e.kind, e.at)).collect::<Vec<_>>(), [("Friend 4", Kind::Added, 1_200_000)]);
}
