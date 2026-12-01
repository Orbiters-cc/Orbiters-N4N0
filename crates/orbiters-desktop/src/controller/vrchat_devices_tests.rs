//! The pure parts of VRChat across the member's devices (sync 1130 S): sealing, consent per tuple, codes and look-alike names,
//! the lease, event sequencing and notification ids, batches, the diagnostics' hard cap. The end-to-end tests over two real
//! controllers and the real link are `vrchat_devices_e2e.rs` (beside F's actor tests).

use super::*;
use orbiters_sync::keys::DeviceKey;

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 5 }
}

#[test]
fn a_session_sealed_to_a_device_opens_there_only_and_for_its_request_only() {
    let (giver, asker, other) = (DeviceKey::generate(), DeviceKey::generate(), DeviceKey::generate());
    let bound = binding(&ctx(), &giver.id(), &asker.id(), "r1");
    let sealed = seal(&asker.id(), &bound, b"auth cookie bytes").unwrap();
    assert_eq!(open(&asker.to_bytes(), &bound, &sealed).unwrap().as_slice(), b"auth cookie bytes");
    assert!(open(&other.to_bytes(), &bound, &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&ctx(), &giver.id(), &asker.id(), "r2"), &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&Ctx { env: "development".into(), member: 5 }, &giver.id(), &asker.id(), "r1"), &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&ctx(), &other.id(), &asker.id(), "r1"), &sealed).is_none());
    let mut bad = sealed.clone();
    bad[40] ^= 1;
    assert!(open(&asker.to_bytes(), &bound, &bad).is_none());
    assert!(!sealed.windows(6).any(|w| w == b"cookie"));
}

/// S02: "This time" is that request's alone and that account's; "Always" is that device AND that account; a stale press answers
/// nothing; a newer request replaces the device's older question.
#[test]
fn consent_holds_for_its_one_tuple_only() {
    let mut c = Consents::default();
    let now = Instant::now();
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", now), Decision::AskThePerson);
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", now), Decision::AskThePerson);
    assert_eq!(c.asks.len(), 1);
    let first = c.asks[0].id;
    // This time: that request, that account, once.
    let (q, kept) = c.answer(first, Consent::ThisTime, now).unwrap();
    assert!(kept.is_none() && q.request == "r1");
    assert_eq!(c.decide("laptop", "r1", "usr_b", "Bob", now), Decision::AskThePerson, "another account is asked again");
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", now), Decision::Once);
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", now), Decision::AskThePerson, "consumed by that request");
    assert_eq!(c.decide("laptop", "r2", "usr_a", "Alice", now), Decision::AskThePerson, "another request is asked again");
    // A press on a question that is no longer up (replaced by the newer request): nothing.
    assert!(c.answer(first, Consent::Always, now).is_none());
    // Always: kept first (the caller writes it), then for that device and that account only.
    let id = c.asks.iter().find(|q| q.request == "r2").unwrap().id;
    let (_, kept) = c.answer(id, Consent::Always, now).unwrap();
    let kept = kept.expect("an Always is to be kept before it holds");
    assert_eq!(c.decide("laptop", "r3", "usr_a", "Alice", now), Decision::AskThePerson, "not before it is kept");
    c.kept = kept;
    assert_eq!(c.decide("laptop", "r3", "usr_a", "Alice", now), Decision::Always);
    assert!(c.still("laptop", "usr_a", Decision::Always));
    assert_eq!(c.decide("laptop", "r3", "usr_b", "Bob", now), Decision::AskThePerson, "not for another VRChat account");
    assert_eq!(c.decide("studio", "r3", "usr_a", "Alice", now), Decision::AskThePerson, "not for another device");
    // Taken back: what is to be kept no longer allows it; until kept, a blocked state refuses everyone.
    let revoked = c.revoke("laptop").unwrap();
    assert!(revoked.always.is_empty());
    c.blocked = Some(revoked);
    assert_eq!(c.decide("laptop", "r4", "usr_a", "Alice", now), Decision::Refuse);
    assert!(!c.still("laptop", "usr_a", Decision::Always));
}

#[test]
fn no_holds_an_hour_and_unanswered_questions_expire() {
    let mut c = Consents::default();
    let now = Instant::now();
    c.decide("laptop", "r1", "usr_a", "", now);
    let id = c.asks[0].id;
    c.answer(id, Consent::No, now);
    assert_eq!(c.decide("laptop", "r2", "usr_a", "", now + Duration::from_secs(60)), Decision::Refuse);
    assert_eq!(c.decide("laptop", "r2", "usr_a", "", now + NO_LIFE + Duration::from_secs(1)), Decision::AskThePerson);
    c.decide("other", "r9", "usr_a", "", now + NO_LIFE + PROMPT_LIFE + Duration::from_secs(2));
    assert_eq!(c.asks.iter().map(|q| q.device.as_str()).collect::<Vec<_>>(), ["other"]);
}

#[test]
fn a_device_that_left_the_roster_loses_its_consent() {
    let mut c = Consents::default();
    let now = Instant::now();
    c.kept.always.insert(("laptop".into(), "usr_a".into()));
    c.decide("studio", "r1", "usr_a", "", now);
    let roster: BTreeSet<String> = ["studio".to_string()].into();
    let kept = c.keep_only(&roster).expect("Always for the removed device is dropped (to be kept)");
    assert!(kept.always.is_empty() && c.asks.iter().all(|q| q.device == "studio"));
}

/// S06: what is kept belongs to this device's key and the devices' log: another key (Start again) or another log (a start over)
/// reads nothing of it.
#[test]
fn kept_consent_is_bound_to_this_device_s_key_and_log() {
    let scope = Scope { account: "test/kept-binding".into(), device: "key-1".into(), genesis: "g-1".into() };
    let mut kept = Kept { scope: scope.clone(), ..Kept::default() };
    kept.always.insert(("laptop".into(), "usr_a".into()));
    write_kept(&kept).unwrap();
    assert_eq!(read_kept(&scope), kept);
    assert!(read_kept(&Scope { device: "key-2".into(), ..scope.clone() }).always.is_empty(), "a new key");
    assert!(read_kept(&Scope { genesis: "g-2".into(), ..scope.clone() }).always.is_empty(), "a start over");
}

/// S03: a code per key, names cleaned of what could hide or reorder text, look-alike names told.
#[test]
fn devices_are_told_apart_by_their_code_and_look_alike_names_are_said() {
    let (a, b) = (DeviceKey::generate().id(), DeviceKey::generate().id());
    assert_ne!(code_of(&a), code_of(&b));
    assert_eq!(code_of(&a), code_of(&a));
    assert_eq!(code_of(&a).len(), 9);
    assert_eq!(clean_name("Desk\u{202E}CP\u{200B}  PC\n"), "DeskCP PC");
    assert_eq!(clean_name(&"x".repeat(200)).chars().count(), NAME_MOST);
    assert!(look_alike("Travel laptop", "Travel Iaptop"));
    assert!(look_alike("Desk PC", "Desk \u{0420}\u{0421}"), "Cyrillic look-alikes");
    assert!(look_alike("Studio PC", "studio-pc"));
    assert!(!look_alike("Desk PC", "Studio PC"));
    assert!(!look_alike("", ""));
}

#[test]
fn the_lease_goes_to_one_device_and_prefers_the_one_running_vrchat() {
    let (me, other, gone) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
    let roster: BTreeSet<DeviceId> = [other].into();
    let lease = |host: DeviceId, vrchat_running: bool, alive: bool, left_ms: u64| Lease { host, vrchat_running, alive, left_ms };
    assert_eq!(lease_step(None, &me, false, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(Some(&lease(other, false, false, 0)), &me, false, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(Some(&lease(other, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(Some(&lease(other, true, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(Some(&lease(other, false, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(Some(&lease(gone, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Hold { renew: false });
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_RENEW_LEFT - 1)), &me, false, &roster), LeaseStep::Hold { renew: true });
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Hold { renew: true });
}

/// S12: a follower reads the list again on a new term, a gap or the host's word, and only then.
#[test]
fn a_gap_or_a_new_term_reads_the_list_again() {
    let (resync, p) = after(None, 7, 1, false);
    assert!(resync, "a new subscription");
    let (resync, p) = after(Some(p), 7, 2, false);
    assert!(!resync);
    let (resync, p) = after(Some(p), 7, 4, false);
    assert!(resync, "3 was lost");
    let (resync, p) = after(Some(p), 7, 5, true);
    assert!(resync, "the host says it missed messages");
    let (resync, _) = after(Some(p), 8, 6, false);
    assert!(resync, "another term");
}

/// S12: presence messages are never deduplicated by their text (offline, online, offline again all apply); notifications are,
/// by VRChat's own id.
#[test]
fn notifications_are_deduplicated_by_vrchat_s_id_and_presence_never() {
    let offline = r#"{"type":"friend-offline","content":"{\"userId\":\"usr_a\"}"}"#;
    assert_eq!(notification_id(offline), None);
    let invite = r#"{"type":"notification","content":"{\"id\":\"not_1\",\"type\":\"invite\"}"}"#;
    let again = r#"{"type":"notification","content":"{\"type\":\"invite\",\"id\":\"not_1\"}"}"#;
    assert_eq!(notification_id(invite), notification_id(again), "the same notification however its text is laid out");
    let mut n = Notified::default();
    assert!(n.first(notification_id(invite).unwrap()));
    assert!(!n.first(notification_id(again).unwrap()));
    for i in 0..(NOTIFIED_MOST * 2) {
        n.first(i.to_string());
    }
    assert!(n.len() <= NOTIFIED_MOST);
}

/// S12: a batch never passes the size an event may have, and a message too large for any is dropped with a "read again".
#[test]
fn batches_are_capped_by_their_serialized_size() {
    let mut items: VecDeque<Forward> = VecDeque::new();
    for _ in 0..100 {
        items.push_back(Forward::Message("\"".repeat(1000)));
    }
    let (m, _, resync) = take_batch(&mut items);
    let size = serde_json::to_vec(&Events { v: 1, user: "usr_a".into(), term: u64::MAX, seq: u64::MAX, m: m.clone(), up: Some(true), resync: true }).unwrap().len();
    assert!(size <= EVENT_MOST, "{size}");
    assert!(!m.is_empty() && !items.is_empty() && !resync);
    let mut big: VecDeque<Forward> = [Forward::Message("x".repeat(EVENT_MOST)), Forward::Message("small".into())].into();
    let (m, _, resync) = take_batch(&mut big);
    assert_eq!(m, ["small"]);
    assert!(resync);
}

/// S13: the diagnostics file never passes its cap, even when its older copy cannot be replaced.
#[test]
fn the_diagnostics_file_never_passes_its_cap() {
    let dir = orbiters_core::paths::local_data_root().join(format!("ends-cap-{}", random_hex()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vrchat-session-ends.jsonl");
    // The older copy's place is held (a folder there): it can never be replaced.
    std::fs::create_dir_all(path.with_extension("jsonl.1")).unwrap();
    std::fs::write(path.with_extension("jsonl.1").join("held"), b"x").unwrap();
    let line = "y".repeat(100);
    let mut written = 0;
    for _ in 0..100 {
        written += usize::from(append_capped(&path, &line, 1000));
    }
    assert!(std::fs::metadata(&path).unwrap().len() <= 1000);
    assert!(written < 100, "past the cap nothing more is written");
    // With room to move it aside, it goes on (one older copy).
    std::fs::remove_dir_all(path.with_extension("jsonl.1")).unwrap();
    assert!(append_capped(&path, &line, 1000));
    assert!(std::fs::metadata(&path).unwrap().len() <= 1000 && path.with_extension("jsonl.1").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_wire_bodies_read_back_and_unknown_ones_are_refused() {
    let ask = Ask { v: 1, last: Some("usr_test".into()), request: random_hex() };
    assert_eq!(serde_json::from_slice::<Ask>(&serde_json::to_vec(&ask).unwrap()).unwrap(), ask);
    assert_eq!(ask.request.len(), 32);
    for answer in [Answer::Given { sealed: "x".into(), user: "usr_test".into() }, Answer::Asked, Answer::No, Answer::NoSession, Answer::OtherAccount, Answer::Off] {
        let bytes = serde_json::to_vec(&answer).unwrap();
        assert!(bytes.len() <= wire::SESSION_ASK.max_reply as usize);
        assert_eq!(serde_json::from_slice::<Answer>(&bytes).unwrap(), answer);
    }
    assert!(OK.len() <= wire::HOST_EVENTS.max_reply as usize && br#"{"ok":true,"up":false}"#.len() <= wire::HOST_EVENTS.max_reply as usize);
    assert!(serde_json::from_slice::<Answer>(br#"{"a":"something_newer"}"#).is_err());
}

#[test]
fn a_session_s_end_is_recorded_with_what_this_device_knows_and_nothing_personal() {
    let end = SessionEnd { call: "GET /auth/user".into(), status: 401, class: "unauthorized_confirmed", signed_in_for_s: Some(3600), origin: "device", user: Some("usr_secret".into()) };
    let around = Around { others_signed_in: Some(1), others: Some(2), other_signed_in_s_before: Some(12), role: "follower" };
    record_end(&end, &around);
    let ends = ENDS.lock().unwrap();
    let line = ends.iter().rev().find(|l| l["origin"] == "device" && l["devices"]["role"] == "follower").expect("recorded").to_string();
    for part in ["\"call\":\"GET /auth/user\"", "\"status\":401", "\"others_signed_in\":1", "\"other_signed_in_s_before\":12", "\"signed_in_for_s\":3600"] {
        assert!(line.contains(part), "{part} in {line}");
    }
    assert!(!line.contains("usr_secret"), "the account is never written");
}
