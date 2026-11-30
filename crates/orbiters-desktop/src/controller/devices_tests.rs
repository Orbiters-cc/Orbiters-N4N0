//! My devices with two (and three) of this app's real controllers against the in-memory server of `orbiters_sync::fake`: a boop
//! put away on one is put away on the other, an invite received on one shows on the other and a hide on either hides it on both,
//! the friend alerts are one list, nothing another device wrote is written back, and the codes both sides show agree.

use super::*;
use orbiters_core::launcher::{Boop, InviteKind};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::watches::When;
use orbiters_sync::fake::Server;

const MEMBER: u64 = 5;
const ACCOUNT: &str = "usr_00000000-0000-4000-8000-000000000001";

fn controller() -> Shared {
    let mut settings = Settings::default();
    settings.devices.sync = true;
    let ctl = Controller::new(settings);
    ctl.update(|s| {
        s.launcher.source = Source::SignedIn { user_id: ACCOUNT.into(), name: "Pebble".into() };
        s.account.member = Some(format!("production/{MEMBER}"));
    });
    ctl
}

fn replica(server: &Server, name: &str) -> Replica<AnyTransport> {
    let identity = Identity { name: name.into(), platform: "windows".into(), app_version: "0.3.13".into() };
    Replica::new(Client::new(AnyTransport(Box::new(server.transport(MEMBER))), DeviceKey::generate(), identity), "production", None, Saved::default())
}

/// Two controllers whose devices are approved, each with its replica attached.
fn two(server: &Server) -> ((Shared, Shared2), (Shared, Shared2)) {
    let (a, b) = (controller(), controller());
    let mut ra = replica(server, "Desk PC");
    let mut rb = replica(server, "Laptop");
    assert_eq!(ra.connect().unwrap(), Standing::Ready);
    assert_eq!(rb.connect().unwrap(), Standing::Pending);
    ra.compare_with(&rb.id()).unwrap();
    rb.comparisons().unwrap();
    ra.comparisons().unwrap();
    rb.comparisons().unwrap();
    rb.confirm(&ra.id()).unwrap();
    ra.approve(&rb.id()).unwrap();
    assert_eq!(rb.refresh_key().unwrap(), Standing::Ready);
    let (sa, sb) = (a.devices_attach(ra), b.devices_attach(rb));
    ((a, sa), (b, sb))
}

/// What the server's stream would have told `ctl`'s device: followed as the service does.
fn follow(server: &Server, ctl: &Shared, shared: &Shared2) {
    let id = shared.locked().id();
    for (name, data) in server.events(MEMBER, &id) {
        ctl.devices_event(shared, Event::parse(&name, &data.to_string()));
    }
}

fn invite(id: &str) -> Invite {
    Invite { id: id.into(), kind: InviteKind::Invite, from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), place: None, message: "come".into(), received_at: 100 }
}

#[test]
fn a_boop_put_away_on_one_device_is_put_away_on_the_other() {
    let server = Server::default();
    let ((a, _sa), (b, sb)) = two(&server);
    let boop = Boop { id: "bp_1".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.update(|s| s.launcher.boops = vec![boop.clone()]);
    a.devices_dismissed("bp_1");
    follow(&server, &b, &sb);
    assert!(b.view().launcher.boops.is_empty());
    // The server holds it encrypted, under an id that is not the boop's.
    for (_, id, ciphertext) in server.stored(MEMBER) {
        assert!(!id.contains("bp_1") && !ciphertext.unwrap_or_default().contains("bp_1"));
    }
}

#[test]
fn an_invite_received_on_one_shows_on_the_other_and_a_hide_on_either_hides_it_on_both() {
    let server = Server::default();
    let ((a, sa), (b, sb)) = two(&server);
    a.update(|s| s.launcher.invites = vec![invite("not_1")]);
    follow(&server, &b, &sb);
    assert_eq!(b.view().launcher.invites.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["not_1"]);
    // Received on the other device too (VRChat listed it there): nothing new is written.
    let stored = server.stored(MEMBER);
    let mut before = (*b.view()).clone();
    before.launcher.invites.clear();
    b.devices_observe(&before, &b.view());
    assert_eq!(server.stored(MEMBER), stored);
    // Hidden on the laptop: gone from the PC's list, and the PC (no VRChat session here) cannot hide it at VRChat.
    b.update(|s| s.launcher.invites.clear());
    b.devices_invite_hidden("not_1", false);
    follow(&server, &a, &sa);
    assert!(a.view().launcher.invites.is_empty());
    // VRChat lists it again on the PC: it stays hidden.
    a.update(|s| s.launcher.invites = vec![invite("not_1")]);
    follow(&server, &b, &sb);
    a.devices_merge_invites(&sa.locked());
    assert!(a.view().launcher.invites.is_empty());
    // Another VRChat account's invite is not shown on a device signed in to this one.
    let mut other = invite("not_2");
    other.from_name = "Fern".into();
    {
        let mut ra = sa.locked();
        ra.write("invite", "not_2", json!({ "account": "usr_someone_else", "invite": other }), false, 1000).unwrap();
    }
    follow(&server, &b, &sb);
    assert!(b.view().launcher.invites.iter().all(|i| i.id != "not_2"));
}

#[test]
fn the_friend_alerts_are_one_list_and_nothing_is_written_back() {
    let server = Server::default();
    let ((a, sa), (b, sb)) = two(&server);
    // (The controllers of this process share one settings folder: the kept lists count as read, never read from it.)
    a.friend_watch_loaded_for_tests();
    b.friend_watch_loaded_for_tests();
    let watch = Watch { id: 7, account: ACCOUNT.into(), friend: "usr_friend".into(), name: "Moss".into(), when: When::JoinMe, every: false, made_at: 1_700_000_000, armed: true, fired: 0 };
    a.update(|s| s.friend_watch.watches = vec![watch.clone()]);
    a.devices_watches(&[watch.clone()]);
    follow(&server, &b, &sb);
    let theirs = b.view().friend_watch.watches.clone();
    assert_eq!(theirs.len(), 1);
    assert_eq!((theirs[0].friend.as_str(), theirs[0].when, theirs[0].armed), ("usr_friend", When::JoinMe, true));
    // Applying it wrote nothing: the PC is told of no change.
    let stored = server.stored(MEMBER);
    follow(&server, &a, &sa);
    assert_eq!(server.stored(MEMBER), stored);
    // It fired once on the laptop (disarmed there): disarmed on the PC too, under the PC's own number.
    let mut fired = theirs[0].clone();
    fired.armed = false;
    fired.fired = 1;
    b.update(|s| s.friend_watch.watches = vec![fired.clone()]);
    b.devices_watches(&[fired]);
    follow(&server, &a, &sa);
    let mine = a.view().friend_watch.watches.clone();
    assert_eq!((mine[0].id, mine[0].armed, mine[0].fired), (7, false, 1));
    // Stopped on the PC: gone on the laptop.
    a.update(|s| s.friend_watch.watches.clear());
    a.devices_watches(&[]);
    follow(&server, &b, &sb);
    assert!(b.view().friend_watch.watches.is_empty());
}

#[test]
fn a_new_device_is_added_after_both_show_the_same_code_of_one_comparison() {
    let server = Server::default();
    let ((a, sa), _) = two(&server);
    let c = controller();
    let mut rc = replica(&server, "Travel Mac");
    assert_eq!(rc.connect().unwrap(), Standing::Pending);
    let c_id = rc.id();
    let sc = c.devices_attach(rc);
    a.devices_show(&mut sa.locked(), Standing::Ready).unwrap();
    let row = a.view().devices.devices.iter().find(|d| d.id == c_id.to_string()).cloned().unwrap();
    assert!(row.pending && row.code.is_none() && !row.comparing);
    // Adding before comparing is refused (the server's rule), and nothing reaches the new device.
    a.devices_run(Command::Approve(c_id.to_string()));
    assert_eq!(sc.locked().refresh_key().unwrap(), Standing::Pending);
    // One press of Compare codes on the PC; the two devices then move it on as their streams tell them.
    a.devices_run(Command::Compare(c_id.to_string()));
    assert!(a.view().devices.devices.iter().any(|d| d.id == c_id.to_string() && d.comparing));
    c.devices_show(&mut sc.locked(), Standing::Pending).unwrap();
    assert_eq!(c.view().devices.comparing_with, vec!["Desk PC".to_string()]);
    a.devices_show(&mut sa.locked(), Standing::Ready).unwrap();
    c.devices_show(&mut sc.locked(), Standing::Pending).unwrap();
    let on_a = a.view().devices.devices.iter().find(|d| d.id == c_id.to_string()).and_then(|d| d.code.clone()).unwrap();
    let on_c = c.view().devices.codes.clone();
    let a_id = sa.locked().id().to_string();
    assert_eq!(on_c, vec![Compared { id: a_id.clone(), name: "Desk PC".into(), code: on_a.clone(), confirmed: false }]);
    assert_eq!(on_a.len(), 6);
    a.devices_run(Command::Approve(c_id.to_string()));
    // Approved there, but the person has not said here that the code is the same: no key is taken yet.
    assert_eq!(sc.locked().refresh_key().unwrap(), Standing::Pending);
    c.devices_run(Command::Confirm(a_id));
    assert!(sc.locked().ready());
    assert_eq!(c.view().devices.state, State::Ready);
}

#[test]
fn a_start_over_is_told_loudly_on_the_other_devices_naming_the_device() {
    let server = Server::default();
    let ((a, sa), (b, _sb)) = two(&server);
    a.devices_show(&mut sa.locked(), Standing::Ready).unwrap();
    b.devices_run(Command::StartOver);
    follow(&server, &a, &sa);
    let shown = a.view().devices.clone();
    assert_eq!(shown.state, State::Pending);
    assert_eq!(shown.reset.as_ref().map(|r| r.name.as_str()), Some("Laptop"));
    assert!(sa.locked().ring().is_none());
    // Told once, not at every refresh.
    let told = a.devices.locked().told_reset.clone();
    assert!(told.is_some());
    a.devices_show(&mut sa.locked(), Standing::Pending).unwrap();
    assert_eq!(a.devices.locked().told_reset, told);
}

#[test]
fn a_change_made_under_one_orbiters_account_is_never_sent_under_another() {
    let server = Server::default();
    let ((a, _sa), _) = two(&server);
    // Another member signs in here while the replica of the first is still up.
    a.update(|s| s.account.member = Some("production/6".into()));
    a.devices_dismissed("bp_other");
    assert!(server.stored(MEMBER).iter().all(|(kind, ..)| kind != "dismissed"));
    // Its note waits for its own account (and an event of the first account is not applied any more).
    assert!(a.devices.locked().notes.iter().all(|(account, _)| account == "production/6"));
}

#[test]
fn alerts_made_apart_on_two_devices_both_survive() {
    let server = Server::default();
    let ((a, sa), (b, sb)) = two(&server);
    a.friend_watch_loaded_for_tests();
    b.friend_watch_loaded_for_tests();
    a.devices_publish_all(&mut sa.locked());
    b.devices_publish_all(&mut sb.locked());
    let w = |id: u64, friend: &str| Watch { id, account: ACCOUNT.into(), friend: friend.into(), name: friend.into(), when: When::Online, every: true, made_at: 1_700_000_000 + id, armed: true, fired: 0 };
    let (wa, wb) = (w(1, "usr_a"), w(2, "usr_b"));
    a.update(|s| s.friend_watch.watches = vec![wa.clone()]);
    a.devices_watches(&[wa.clone()]);
    b.update(|s| s.friend_watch.watches = vec![wb.clone()]);
    b.devices_watches(&[wb.clone()]);
    follow(&server, &a, &sa);
    follow(&server, &b, &sb);
    follow(&server, &a, &sa);
    for ctl in [&a, &b] {
        let mut friends: Vec<String> = ctl.view().friend_watch.watches.iter().map(|w| w.friend.clone()).collect();
        friends.sort();
        assert_eq!(friends, ["usr_a", "usr_b"]);
    }
}

#[test]
fn nothing_is_noted_while_my_devices_is_off() {
    let ctl = Controller::new(Settings::default());
    ctl.devices_dismissed("bp_9");
    assert!(ctl.devices.locked().notes.is_empty());
    assert_eq!(ctl.view().devices.state, State::Off);
}
