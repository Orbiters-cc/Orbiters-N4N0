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
    ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: ACCOUNT.into(), name: "Pebble".into() });
    ctl
}

fn replica(server: &Server, name: &str) -> Replica<AnyTransport> {
    let identity = Identity { name: name.into(), platform: "windows".into(), app_version: "0.3.13".into() };
    Replica::new(Client::new(AnyTransport(Box::new(server.transport(MEMBER))), DeviceKey::generate(), identity), None, Saved::default())
}

/// Two controllers whose devices are approved, each with its replica attached.
fn two(server: &Server) -> ((Shared, Shared2), (Shared, Shared2)) {
    let (a, b) = (controller(), controller());
    let mut ra = replica(server, "Desk PC");
    let mut rb = replica(server, "Laptop");
    assert_eq!(ra.connect().unwrap(), Standing::Ready);
    assert_eq!(rb.connect().unwrap(), Standing::Pending);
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
    // (Both controllers of this test share one settings folder: each reads its kept list now, before the other writes it.)
    a.friend_watch_load();
    b.friend_watch_load();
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
fn a_new_device_and_the_approving_one_show_the_same_code() {
    let server = Server::default();
    let ((a, sa), _) = two(&server);
    let c = controller();
    let mut rc = replica(&server, "Travel Mac");
    assert_eq!(rc.connect().unwrap(), Standing::Pending);
    let c_id = rc.id();
    c.devices_show(&rc, Standing::Pending).unwrap();
    let a_id = sa.locked().id();
    let waiting = c.view().devices.clone();
    assert_eq!(waiting.state, State::Pending);
    let shown_on_c = waiting.codes.iter().find(|(name, _)| name == "Desk PC").map(|(_, code)| code.clone()).unwrap();
    a.devices_show(&sa.locked(), Standing::Ready).unwrap();
    let listed = a.view().devices.clone();
    let row = listed.devices.iter().find(|d| d.id == c_id.to_string()).unwrap();
    assert!(row.pending);
    assert_eq!(row.code.as_deref(), Some(shown_on_c.as_str()));
    assert_eq!(shown_on_c, pairing_code(&a_id, &c_id));
    assert_eq!(listed.this_name, "Desk PC");
}

#[test]
fn nothing_is_noted_while_my_devices_is_off() {
    let ctl = Controller::new(Settings::default());
    ctl.devices_dismissed("bp_9");
    assert!(ctl.devices.locked().notes.is_empty());
    assert_eq!(ctl.view().devices.state, State::Off);
}
