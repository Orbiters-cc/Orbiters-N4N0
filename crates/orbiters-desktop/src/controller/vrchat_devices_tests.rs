//! The pure parts of VRChat across the member's devices (sync 1130 S): the sealed session, the consent, the lease, the dedupe.
//! The end-to-end tests over two real controllers and the real link are `vrchat_devices_e2e.rs` (beside F's actor tests).

use super::*;
use orbiters_sync::keys::DeviceKey;

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 5 }
}

#[test]
fn a_session_sealed_to_a_device_opens_there_only_and_for_its_question_only() {
    let (giver, asker, other) = (DeviceKey::generate(), DeviceKey::generate(), DeviceKey::generate());
    let bound = binding(&ctx(), &giver.id(), &asker.id(), "n1");
    let sealed = seal(&asker.id(), &bound, b"auth cookie bytes").unwrap();
    assert_eq!(open(&asker.to_bytes(), &bound, &sealed).unwrap().as_slice(), b"auth cookie bytes");
    // Another device, another question, another account, another giver: nothing.
    assert!(open(&other.to_bytes(), &bound, &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&ctx(), &giver.id(), &asker.id(), "n2"), &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&Ctx { env: "development".into(), member: 5 }, &giver.id(), &asker.id(), "n1"), &sealed).is_none());
    assert!(open(&asker.to_bytes(), &binding(&ctx(), &other.id(), &asker.id(), "n1"), &sealed).is_none());
    // Damaged on the way: nothing.
    let mut bad = sealed.clone();
    bad[40] ^= 1;
    assert!(open(&asker.to_bytes(), &bound, &bad).is_none());
    // The sealed bytes never hold the plain text.
    assert!(!sealed.windows(6).any(|w| w == b"cookie"));
}

#[test]
fn the_person_is_asked_once_and_their_answer_holds_as_said() {
    let mut c = Consents::default();
    let now = Instant::now();
    assert_eq!(c.decide("laptop", now), Decision::AskThePerson);
    assert_eq!(c.decide("laptop", now), Decision::AskThePerson);
    assert_eq!(c.asks.len(), 1, "one question per device");
    // This time: one session, then asked again.
    assert_eq!(c.answer("laptop", Consent::ThisTime, now), Some(false));
    assert_eq!(c.decide("laptop", now), Decision::Give);
    assert_eq!(c.decide("laptop", now), Decision::AskThePerson);
    // No: refused for an hour, then asked again.
    assert_eq!(c.answer("laptop", Consent::No, now), Some(false));
    assert_eq!(c.decide("laptop", now + Duration::from_secs(60)), Decision::Refuse);
    assert_eq!(c.decide("laptop", now + NO_LIFE + Duration::from_secs(1)), Decision::AskThePerson);
    // Always: kept (to be written), silent from then on, until taken back.
    assert_eq!(c.answer("laptop", Consent::Always, now), Some(true));
    assert!(c.kept.always.contains("laptop"));
    for _ in 0..3 {
        assert_eq!(c.decide("laptop", now), Decision::Give);
    }
    assert!(c.revoke("laptop"));
    assert_eq!(c.decide("laptop", now), Decision::AskThePerson);
    // An answer with no question up does nothing.
    assert_eq!(c.answer("nobody", Consent::Always, now), None);
    assert!(!c.kept.always.contains("nobody"));
}

#[test]
fn a_device_that_left_the_roster_loses_its_consent() {
    let mut c = Consents::default();
    let now = Instant::now();
    c.decide("laptop", now);
    c.answer("laptop", Consent::Always, now);
    c.decide("studio", now);
    let roster: BTreeSet<String> = ["studio".to_string()].into();
    assert!(c.keep_only(&roster), "Always for the removed device is dropped (to be written)");
    assert!(c.kept.always.is_empty() && c.asks.iter().all(|(d, _)| d == "studio"));
}

#[test]
fn a_question_left_unanswered_expires() {
    let mut c = Consents::default();
    let now = Instant::now();
    c.decide("laptop", now);
    c.decide("other", now + PROMPT_LIFE + Duration::from_secs(1));
    assert_eq!(c.asks.iter().map(|(d, _)| d.as_str()).collect::<Vec<_>>(), ["other"]);
}

#[test]
fn the_lease_goes_to_one_device_and_prefers_the_one_running_vrchat() {
    let (me, other, gone) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
    let roster: BTreeSet<DeviceId> = [other].into();
    let lease = |host: DeviceId, vrchat_running: bool, alive: bool, left_ms: u64| Lease { host, vrchat_running, alive, left_ms };
    // None, lapsed or said goodbye: claimed.
    assert_eq!(lease_step(None, &me, false, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(Some(&lease(other, false, false, 0)), &me, false, &roster), LeaseStep::Claim);
    // Held by another: followed, unless VRChat runs here and not there.
    assert_eq!(lease_step(Some(&lease(other, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(Some(&lease(other, true, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(Some(&lease(other, false, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Claim);
    // A holder no longer among the devices holds nothing.
    assert_eq!(lease_step(Some(&lease(gone, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Claim);
    // Mine: renewed when its life runs low, or when VRChat started or stopped here.
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_TTL_MS)), &me, false, &roster), LeaseStep::Hold { renew: false });
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_RENEW_LEFT - 1)), &me, false, &roster), LeaseStep::Hold { renew: true });
    assert_eq!(lease_step(Some(&lease(me, false, true, LEASE_TTL_MS)), &me, true, &roster), LeaseStep::Hold { renew: true });
}

#[test]
fn a_forwarded_message_is_applied_once() {
    let mut seen = Seen::default();
    let now = Instant::now();
    assert!(seen.first("a", now));
    assert!(!seen.first("a", now), "the same message from two hosts in a hand-over");
    assert!(seen.first("b", now));
    assert!(seen.first("a", now + SEEN_FOR + Duration::from_secs(1)), "an old one is forgotten");
    for i in 0..(SEEN_MOST * 2) {
        seen.first(&i.to_string(), now);
    }
    assert!(seen.order.len() <= SEEN_MOST && seen.set.len() == seen.order.len(), "bounded");
}

#[test]
fn the_wire_bodies_read_back_and_unknown_ones_are_refused() {
    let ask = Ask { v: 1, last: Some("usr_test".into()), nonce: nonce() };
    assert_eq!(serde_json::from_slice::<Ask>(&serde_json::to_vec(&ask).unwrap()).unwrap(), ask);
    assert_eq!(ask.nonce.len(), 32);
    for answer in [Answer::Given { sealed: "x".into(), user: "usr_test".into() }, Answer::Asked, Answer::No, Answer::NoSession, Answer::OtherAccount, Answer::Off] {
        let bytes = serde_json::to_vec(&answer).unwrap();
        assert!(bytes.len() <= wire::SESSION_ASK.max_reply as usize);
        assert_eq!(serde_json::from_slice::<Answer>(&bytes).unwrap(), answer);
    }
    let events = Events { v: 1, user: "usr_test".into(), m: vec!["{}".into()], up: Some(true), resync: false };
    assert_eq!(serde_json::from_slice::<Events>(&serde_json::to_vec(&events).unwrap()).unwrap(), events);
    assert!(serde_json::from_slice::<Answer>(br#"{"a":"something_newer"}"#).is_err());
}

#[test]
fn a_session_s_end_is_recorded_with_what_this_device_knows_and_nothing_personal() {
    let end = SessionEnd { call: "GET /auth/user".into(), status: 401, class: "unauthorized_confirmed", signed_in_for_s: Some(3600), origin: "device" };
    let around = Around { others_signed_in: Some(1), others: Some(2), other_signed_in_s_before: Some(12), role: "follower" };
    record_end(&end, &around);
    let ends = ENDS.lock().unwrap();
    let line = ends.iter().rev().find(|l| l["origin"] == "device" && l["devices"]["role"] == "follower").expect("recorded").to_string();
    for part in ["\"call\":\"GET /auth/user\"", "\"status\":401", "\"others_signed_in\":1", "\"other_signed_in_s_before\":12", "\"signed_in_for_s\":3600"] {
        assert!(line.contains(part), "{part} in {line}");
    }
}
