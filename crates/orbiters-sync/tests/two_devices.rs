//! Two and three devices of the real code against the in-memory server (`orbiters_sync::fake`): approval with matching codes, the
//! mailbox carrying what one device did to the others encrypted, conflicts merged by the kinds' rules, a removal rotating the key,
//! "Start over", the link items and direct messages.

use orbiters_sync::api::{Client, Event, Identity};
use orbiters_sync::fake::Server;
use orbiters_sync::replica::{Replica, Saved, Standing};
use orbiters_sync::DeviceKey;
use serde_json::json;

const MEMBER: u64 = 77;

fn device(server: &Server, name: &str) -> Replica<orbiters_sync::fake::Fake> {
    let identity = Identity { name: name.into(), platform: "windows".into(), app_version: "0.3.13".into() };
    Replica::new(Client::new(server.transport(MEMBER), DeviceKey::generate(), identity), "production", None, Saved::default())
}

/// The comparison of codes between an approved device and a pending one, as the two apps run it: the code each shows.
fn compare(approver: &mut Replica<orbiters_sync::fake::Fake>, pending: &mut Replica<orbiters_sync::fake::Fake>) -> (Option<String>, Option<String>) {
    approver.compare_with(&pending.id()).unwrap();
    pending.comparisons().unwrap();
    let a = approver.comparisons().unwrap().into_iter().find(|v| v.pending == pending.id()).and_then(|v| v.code);
    let n = pending.comparisons().unwrap().into_iter().find(|v| v.approver == approver.id()).and_then(|v| v.code);
    // The person saw the same code on both: pressed on each.
    if a.is_some() && a == n {
        pending.confirm(&approver.id()).unwrap();
    }
    (a, n)
}

/// A member's PC (first, holding the key) and laptop approved by it.
fn pair(server: &Server) -> (Replica<orbiters_sync::fake::Fake>, Replica<orbiters_sync::fake::Fake>) {
    let mut pc = device(server, "Desk PC");
    let mut laptop = device(server, "Laptop");
    assert_eq!(pc.connect().unwrap(), Standing::Ready);
    assert_eq!(laptop.connect().unwrap(), Standing::Pending);
    let (a, n) = compare(&mut pc, &mut laptop);
    assert!(a.is_some() && a == n);
    pc.approve(&laptop.id()).unwrap();
    assert_eq!(laptop.refresh_key().unwrap(), Standing::Ready);
    (pc, laptop)
}

#[test]
fn a_new_device_waits_for_approval_and_both_sides_show_the_same_code() {
    let server = Server::default();
    let mut pc = device(&server, "Desk PC");
    let mut laptop = device(&server, "Laptop");
    assert_eq!(pc.connect().unwrap(), Standing::Ready);
    assert_eq!(pc.ring().unwrap().epoch(), 1);
    server.events(MEMBER, &pc.id());
    assert_eq!(laptop.connect().unwrap(), Standing::Pending);
    assert!(laptop.ring().is_none());
    // The PC is told; the code it shows for the laptop is the one the laptop shows for the PC.
    let events = server.events(MEMBER, &pc.id());
    assert!(events.iter().any(|(e, _)| Event::parse(e, "{}") == Event::DevicesChanged));
    let listed = pc.devices().unwrap();
    let pending = listed.devices.iter().find(|d| !d.approved()).unwrap();
    assert_eq!(pending.name, "Laptop");
    // A pending device reads nothing, and is not approved before the two compared their codes.
    assert!(laptop.catch_up(0).is_err());
    assert!(pc.approve(&laptop.id()).is_err());
    let (a, n) = compare(&mut pc, &mut laptop);
    assert_eq!(a.as_deref().map(str::len), Some(6));
    assert_eq!(a, n);
    pc.approve(&laptop.id()).unwrap();
    assert_eq!(laptop.refresh_key().unwrap(), Standing::Ready);
    // The same keys (each ring names the roster its sealer trusted).
    assert_eq!(laptop.ring().unwrap().epochs(), pc.ring().unwrap().epochs());
    assert_eq!(laptop.ring().unwrap().id_key(), pc.ring().unwrap().id_key());
    // Signing in again later finds both as they are.
    assert_eq!(laptop.connect().unwrap(), Standing::Ready);
}

#[test]
fn a_dismissal_on_one_device_reaches_the_other_and_the_server_sees_no_id() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    server.events(MEMBER, &laptop.id());
    pc.write("dismissed", "boop:bp_0001", json!({ "what": "boop", "at": 1000 }), false, 1000).unwrap();
    let told = server.events(MEMBER, &laptop.id());
    assert!(told.iter().any(|(e, d)| matches!(Event::parse(e, &d.to_string()), Event::MailboxChanged { ref kind, .. } if kind == "dismissed")));
    // The writer is not told of its own write.
    assert!(server.events(MEMBER, &pc.id()).iter().all(|(e, _)| e != "mailbox_changed"));
    // (Besides the PC's roster item saying it added the laptop.)
    let changes: Vec<_> = laptop.catch_up(2000).unwrap().into_iter().filter(|c| c.kind != "roster").collect();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].record.as_ref().unwrap().source, "boop:bp_0001");
    for (kind, id, ciphertext) in server.stored(MEMBER).into_iter().filter(|(k, ..)| k != "roster") {
        assert_eq!(kind, "dismissed");
        assert!(!id.contains("bp_0001") && !ciphertext.unwrap().contains("bp_0001"));
    }
    // Dismissing it again anywhere writes nothing more (a set only grows).
    let before = server.stored(MEMBER);
    laptop.write("dismissed", "boop:bp_0001", json!({ "what": "boop", "at": 3000 }), false, 3000).unwrap();
    assert_eq!(server.stored(MEMBER), before);
    // Nothing new: an empty catch-up.
    assert!(pc.catch_up(4000).unwrap().is_empty());
}

#[test]
fn a_hide_written_without_having_seen_the_invite_still_wins() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    pc.write("invite", "not_1", json!({ "from_name": "Someone" }), false, 1000).unwrap();
    // The laptop hides it before it caught up: its write meets a conflict, merges (the tombstone wins), and writes again.
    let hidden = laptop.write("invite", "not_1", serde_json::Value::Null, true, 900).unwrap();
    assert!(hidden.deleted);
    // The PC receives it again later from VRChat: still hidden after catching up.
    let changes = pc.catch_up(5000).unwrap();
    assert!(changes[0].record.as_ref().unwrap().deleted);
    let again = pc.write("invite", "not_1", json!({ "from_name": "Someone" }), false, 6000).unwrap();
    assert!(again.deleted);
    // A friend alert is a register: the newest write wins wherever it was made.
    pc.write("alert", "w1", json!({ "every": false }), false, 7000).unwrap();
    laptop.catch_up(7500).unwrap();
    laptop.write("alert", "w1", json!({ "every": true }), false, 8000).unwrap();
    pc.catch_up(9000).unwrap();
    assert_eq!(pc.records("alert")[0].body["every"], true);
}

#[test]
fn removing_a_device_rotates_the_key_and_the_removed_one_reads_nothing_more() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    let mut phone = device(&server, "Phone");
    phone.connect().unwrap();
    compare(&mut pc, &mut phone);
    pc.approve(&phone.id()).unwrap();
    phone.refresh_key().unwrap();
    pc.write("dismissed", "boop:a", json!({}), false, 1000).unwrap();
    laptop.publish_link(b"laptop-addr", 1000).unwrap();
    pc.remove(&laptop.id()).unwrap();
    assert_eq!(pc.ring().unwrap().epoch(), 2);
    // The laptop was told, and lost its session; registering again makes it a new pending device.
    assert!(server.events(MEMBER, &laptop.id()).iter().any(|(e, _)| e == "removed"));
    assert!(laptop.catch_up(2000).is_err());
    assert_eq!(laptop.connect().unwrap(), Standing::Pending);
    // The phone gets the new key, still reads the item of epoch 1, and writes it again under epoch 2.
    assert_eq!(phone.refresh_key().unwrap(), Standing::Ready);
    assert_eq!(phone.ring().unwrap().epoch(), 2);
    let changes = phone.catch_up(3000).unwrap();
    assert!(changes.iter().any(|c| c.record.as_ref().is_some_and(|r| r.source == "boop:a")));
    assert!(phone.saved().entries.values().filter(|e| e.record.is_some()).all(|e| e.epoch == 2));
    // The laptop's link is a tombstone.
    assert!(phone.links().is_empty());
    // Writing under the old key is refused, so the PC's next write takes the new one first.
    pc.write("dismissed", "boop:b", json!({}), false, 4000).unwrap();
    assert_eq!(phone.catch_up(5000).unwrap().into_iter().filter(|c| c.kind == "dismissed").count(), 1);
}

#[test]
fn start_over_makes_a_new_key_and_every_other_device_must_be_approved_again() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    pc.write("dismissed", "boop:old", json!({}), false, 1000).unwrap();
    let old = pc.ring().unwrap().clone();
    laptop.start_over().unwrap();
    assert_eq!(laptop.ring().unwrap().epoch(), 2);
    assert_ne!(laptop.ring().unwrap().id_key(), old.id_key());
    assert!(laptop.catch_up(2000).unwrap().is_empty());
    // The PC is told loudly, and its own record says who reset it.
    assert!(server.events(MEMBER, &pc.id()).iter().any(|(e, d)| e == "devices_reset" && d["by"] == laptop.id().to_string()));
    assert_eq!(pc.refresh_key().unwrap(), Standing::Pending);
    assert!(pc.ring().is_none());
    let mine = pc.devices().unwrap().devices.into_iter().find(|d| d.this).unwrap();
    assert_eq!(mine.reset_by, Some(laptop.id()));
    // Nothing is shared with it again without a comparison.
    assert!(laptop.approve(&pc.id()).is_err());
    compare(&mut laptop, &mut pc);
    laptop.approve(&pc.id()).unwrap();
    assert_eq!(pc.refresh_key().unwrap(), Standing::Ready);
    // Nothing of before: only the laptop's roster item about the PC.
    assert!(pc.catch_up(3000).unwrap().iter().all(|c| c.kind == "roster"));
    assert!(pc.records("dismissed").is_empty());
}

#[test]
fn links_and_direct_messages_between_devices() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    pc.publish_link(b"pc-addr", 1000).unwrap();
    laptop.publish_link(b"laptop-addr", 1000).unwrap();
    pc.catch_up(2000).unwrap();
    laptop.catch_up(2000).unwrap();
    assert_eq!(orbiters_sync::link::read_all(&pc), vec![(laptop.id(), b"laptop-addr".to_vec(), 1000)]);
    assert_eq!(orbiters_sync::link::read_all(&laptop), vec![(pc.id(), b"pc-addr".to_vec(), 1000)]);
    server.events(MEMBER, &laptop.id());
    pc.send(Some(&laptop.id()), "ping", json!({ "n": 1 })).unwrap();
    let (name, data) = server.events(MEMBER, &laptop.id()).into_iter().find(|(e, _)| e == "message").unwrap();
    let Event::Message(message) = Event::parse(&name, &data.to_string()) else { panic!("not a message") };
    assert_eq!(laptop.open_message(&message), Some(("ping".to_string(), json!({ "n": 1 }))));
    // Another member's ring does not open it.
    let stranger = Server::default();
    let mut other = device(&stranger, "Other");
    other.connect().unwrap();
    assert_eq!(other.open_message(&message), None);
}

#[test]
fn another_account_signed_in_here_keeps_nothing_of_the_first() {
    let server = Server::default();
    let (mut pc, _laptop) = pair(&server);
    pc.write("dismissed", "boop:x", json!({}), false, 1000).unwrap();
    // The same install, its kept state, now signed in to Orbiters as another member.
    let identity = Identity { name: "Desk PC".into(), platform: "windows".into(), app_version: "0.3.13".into() };
    let mut again = Replica::new(Client::new(server.transport(MEMBER + 1), DeviceKey::generate(), identity), "production", pc.ring().cloned(), pc.saved().clone());
    assert_eq!(again.connect().unwrap(), Standing::Ready);
    assert!(again.saved().entries.is_empty());
    assert_eq!(again.saved().member_id, MEMBER + 1);
    assert_eq!(again.ring().unwrap().member_id, MEMBER + 1);
    assert!(again.records("dismissed").is_empty());
}

#[test]
fn a_server_in_the_middle_cannot_make_the_codes_match() {
    let server = Server::default();
    let mut pc = device(&server, "Desk PC");
    let mut laptop = device(&server, "Laptop");
    pc.connect().unwrap();
    laptop.connect().unwrap();
    // The server hands the PC another value than the laptop sent: the two codes differ, so the person refuses.
    pc.compare_with(&laptop.id()).unwrap();
    laptop.comparisons().unwrap();
    server.tamper(MEMBER, &laptop.id(), |p| p.nonce = Some(orbiters_sync::ids::b64u(&[9u8; 32])));
    let a = pc.comparisons().unwrap()[0].code.clone();
    let n = laptop.comparisons().unwrap()[0].code.clone();
    assert!(a.is_some() && n.is_some());
    assert_ne!(a, n);
    // A reveal that does not open the commitment (the server swapping it after the fact) is flagged on the new device.
    pc.compare_with(&laptop.id()).unwrap();
    laptop.comparisons().unwrap();
    pc.comparisons().unwrap();
    server.tamper(MEMBER, &laptop.id(), |p| p.reveal = Some(orbiters_sync::ids::b64u(&[8u8; 32])));
    let view = laptop.comparisons().unwrap().into_iter().find(|v| v.approver == pc.id()).unwrap();
    assert!(view.broken && view.code.is_none());
}

#[test]
fn a_key_from_a_device_nobody_added_is_never_taken() {
    let server = Server::default();
    let (mut pc, mut laptop) = pair(&server);
    pc.write("dismissed", "boop:x", json!({}), false, 1000).unwrap();
    // The server makes up a ring of its own, sealed and signed by a key of its own, for epoch 2.
    let rogue = DeviceKey::generate();
    let ring = orbiters_sync::KeyRing::new("production", MEMBER, 2).with_roster(&[laptop.id(), rogue.id()].into_iter().collect());
    let sealed = ring.seal_to(&laptop.id()).unwrap();
    let signature = rogue.sign_envelope("production", MEMBER, &laptop.id(), 2, &sealed);
    server.set_envelope(MEMBER, &laptop.id(), 2, &sealed, &signature, &rogue.id());
    assert!(laptop.refresh_key().is_err());
    assert_eq!(laptop.ring().unwrap().epoch(), 1);
    // Nor by a new device that did not confirm that sealer's code.
    let mut phone = device(&server, "Phone");
    assert_eq!(phone.connect().unwrap(), Standing::Pending);
    let sealed = ring.seal_to(&phone.id()).unwrap();
    let signature = rogue.sign_envelope("production", MEMBER, &phone.id(), 2, &sealed);
    server.set_envelope(MEMBER, &phone.id(), 2, &sealed, &signature, &rogue.id());
    assert_eq!(phone.refresh_key().unwrap(), Standing::Pending);
    assert!(phone.ring().is_none());
    // A trusted sealer's signature over something else (another epoch) is refused too.
    let mut tablet = device(&server, "Tablet");
    tablet.connect().unwrap();
    compare(&mut pc, &mut tablet);
    pc.approve(&tablet.id()).unwrap();
    let real = pc.ring().unwrap().clone();
    let sealed = real.clone().with_roster(&[pc.id(), tablet.id()].into_iter().collect()).seal_to(&tablet.id()).unwrap();
    let wrong = pc.client.key().sign_envelope("production", MEMBER, &tablet.id(), 7, &sealed);
    server.set_envelope(MEMBER, &tablet.id(), 1, &sealed, &wrong, &pc.id());
    assert!(tablet.refresh_key().is_err());
    assert!(tablet.ring().is_none());
}

#[test]
fn a_rotation_seals_only_to_devices_one_of_yours_added() {
    let server = Server::default();
    let (mut pc, laptop) = pair(&server);
    let mut phone = device(&server, "Phone");
    phone.connect().unwrap();
    compare(&mut pc, &mut phone);
    pc.approve(&phone.id()).unwrap();
    phone.refresh_key().unwrap();
    server.inject_approved(MEMBER, &DeviceKey::generate().id());
    assert!(pc.remove(&laptop.id()).is_err());
    assert_eq!(pc.ring().unwrap().epoch(), 1);
    // The phone learnt of the laptop's approval through the roster item: it trusts the same devices as the PC.
    phone.catch_up(5000).unwrap();
    assert_eq!(phone.saved().trusted, pc.saved().trusted);
}
