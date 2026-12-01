//! The pure parts of VRChat across the member's devices (sync 1130 S): sealing, consent per question, codes and conflicts, the
//! store, the lease, event sequencing and loss, queues, notification ids, batches, the diagnostics' hard cap. The end-to-end tests
//! over two real controllers and the real link are `vrchat_devices_e2e.rs` (beside F's actor tests).

use super::*;
use orbiters_sync::keys::DeviceKey;

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 5 }
}

fn consents() -> Consents {
    Consents { kept: Some(Kept::default()), ..Consents::default() }
}

#[test]
fn a_session_sealed_to_a_device_opens_there_only_and_for_its_request_only() {
    // Round 4: the foundation's sealed payloads, with this stream's domain and binding.
    let (giver, asker, other) = (DeviceKey::generate(), DeviceKey::generate(), DeviceKey::generate());
    let bound = binding(&ctx(), &giver.id(), &asker.id(), "r1");
    let open = |key: &DeviceKey, bound: &[u8], sealed: &[u8]| keys::open_payload(key, SEAL_DOMAIN, bound, sealed).ok();
    let sealed = keys::seal_payload(&asker.id(), SEAL_DOMAIN, &bound, b"auth cookie bytes").unwrap();
    assert_eq!(open(&asker, &bound, &sealed).unwrap().as_slice(), b"auth cookie bytes");
    assert!(open(&other, &bound, &sealed).is_none());
    assert!(open(&asker, &binding(&ctx(), &giver.id(), &asker.id(), "r2"), &sealed).is_none());
    assert!(open(&asker, &binding(&Ctx { env: "development".into(), member: 5 }, &giver.id(), &asker.id(), "r1"), &sealed).is_none());
    assert!(open(&asker, &binding(&ctx(), &other.id(), &asker.id(), "r1"), &sealed).is_none());
    assert!(keys::open_payload(&asker, "another-use/1", &bound, &sealed).is_err());
    let mut bad = sealed.clone();
    bad[40] ^= 1;
    assert!(open(&asker, &bound, &bad).is_none());
    assert!(!sealed.windows(6).any(|w| w == b"cookie"));
}

/// S02: This time for that request and account, Always for that device and account, and the person asked once a request.
#[test]
fn consent_holds_for_its_one_tuple_only() {
    let mut c = consents();
    let now = Instant::now();
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson);
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson);
    assert_eq!(c.asks.len(), 1);
    let q = c.asks[0].clone();
    let q = c.take(&q.id, "CODE", "Alice", now).unwrap();
    c.once(&q, now);
    assert_eq!(c.decide("laptop", "r1", "usr_b", "Bob", "CODE", false, false, now), Decision::AskThePerson, "another account");
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::Once);
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson, "consumed");
    c.kept.as_mut().unwrap().grants.insert(grant_key("laptop", "usr_a"), Grant::Always);
    assert_eq!(c.decide("laptop", "r9", "usr_a", "Alice", "CODE", false, false, now), Decision::Always);
    assert_eq!(c.decide("laptop", "r9", "usr_b", "Bob", "CODE", false, false, now), Decision::AskThePerson, "Always is for that account");
    c.kept.as_mut().unwrap().grants.insert(grant_key("laptop", "usr_a"), Grant::Revoked);
    assert!(!c.still("laptop", "usr_a", Decision::Always));
}

/// Round 3 S02: a press answers only the question it was made on, with the code and account it showed; question ids are random,
/// so one made by a share before (recreated since) never matches a question of the new one.
#[test]
fn a_press_on_another_question_or_on_what_was_not_shown_answers_nothing() {
    let now = Instant::now();
    let mut before = consents();
    before.decide("laptop", "r1", "usr_a", "Alice", "AAAA", false, false, now);
    let old = before.asks[0].id.clone();
    // The share is made again: its first question is about another device.
    let mut after = consents();
    after.decide("studio", "r2", "usr_a", "Alice", "AAAA", false, false, now);
    assert_ne!(after.asks[0].id, old, "a question of the share before never matches");
    assert!(after.take(&old, "AAAA", "Alice", now).is_none());
    let id = after.asks[0].id.clone();
    assert_eq!(id.len(), 32);
    assert!(after.take(&id, "BBBB", "Alice", now).is_none(), "another code shown");
    assert!(after.take(&id, "AAAA", "Mallory", now).is_none(), "another account shown");
    assert!(after.take(&id, "AAAA", "Alice", now).is_some());
}

/// Round 3 S03: codes are 80 bits; two member devices with one code are a conflict and are never approved.
#[test]
fn codes_are_eighty_bits_and_a_collision_is_a_conflict() {
    let (a, b, c) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
    let code = code_of(&a);
    assert_eq!(code.len(), 19);
    assert_eq!(code.chars().filter(|ch| *ch != '-').count() * 5, 80);
    assert_ne!(code_of(&a), code_of(&b));
    assert!(colliding(&[a, b, c]).is_empty());
    let same = code_of(&c);
    CODES.lock().unwrap().insert(b.to_string(), same);
    assert_eq!(colliding(&[a, b, c]), [b, c].into());
    CODES.lock().unwrap().remove(&b.to_string());
    let mut cs = consents();
    assert_eq!(cs.decide("laptop", "r1", "usr_a", "Alice", "X", false, true, Instant::now()), Decision::Refuse);
    assert!(cs.asks.is_empty(), "nothing to approve");
}

/// Round 3 S06: an unreadable store gives and takes nothing.
#[test]
fn an_unreadable_store_refuses_everything() {
    let mut c = Consents::default();
    assert_eq!(c.decide("laptop", "r1", "usr_a", "Alice", "X", false, false, Instant::now()), Decision::Refuse);
    assert!(!c.still("laptop", "usr_a", Decision::Once));
    let scope = Scope { account: "test/unreadable".into(), device: "unreadable-key".into(), genesis: "g".into() };
    UNREADABLE.lock().unwrap().insert(scope.device.clone());
    assert!(load(&scope).is_err() && mutate(&scope, |k| k.no_asking = false).is_err());
    UNREADABLE.lock().unwrap().remove(&scope.device);
    let kept = reset(&scope).unwrap();
    assert!(kept.no_asking && kept.grants.is_empty(), "a reset takes nothing until a sign-in here");
}

/// Round 3 S06/S07: the store's changes re-read the newest store: a refusal and a grant made one after the other from any
/// state both hold; a revocation is a tombstone that reads back after a restart; another key's or log's store is not this one's.
#[test]
fn the_store_keeps_every_change_and_revocations_as_tombstones() {
    let scope = Scope { account: "test/store".into(), device: "store-key".into(), genesis: "g-1".into() };
    mutate(&scope, |k| {
        k.grants.insert(grant_key("laptop", "usr_a"), Grant::Always);
    })
    .unwrap();
    mutate(&scope, |k| k.no_asking = true).unwrap();
    mutate(&scope, |k| {
        k.grants.insert(grant_key("laptop", "usr_a"), Grant::Revoked);
    })
    .unwrap();
    let back = load(&scope).unwrap();
    assert!(back.no_asking, "the refusal held through the later write");
    assert_eq!(back.grants.get(&grant_key("laptop", "usr_a")), Some(&Grant::Revoked), "a tombstone, not absence");
    assert_eq!(back.version, 3);
    assert!(load(&Scope { genesis: "g-2".into(), ..scope.clone() }).unwrap().grants.is_empty(), "a start over");
    FAIL_KEPT.lock().unwrap().insert(scope.device.clone());
    assert!(mutate(&scope, |k| k.no_asking = false).is_err());
    FAIL_KEPT.lock().unwrap().remove(&scope.device);
    assert!(load(&scope).unwrap().no_asking, "nothing assumed changed by a failed write");
}

/// Round 3 S16: questions, This-time grants and No's are bounded.
#[test]
fn histories_are_bounded() {
    let mut c = consents();
    let now = Instant::now();
    for i in 0..1000 {
        c.decide(&format!("device-{i}"), "r", "usr_a", "Alice", "X", false, false, now);
    }
    assert!(c.asks.len() <= QUESTIONS_MOST, "{}", c.asks.len());
    for i in 0..1000 {
        c.refuse(&format!("device-{i}"), now);
    }
    assert!(c.no.len() <= QUESTIONS_MOST);
}

#[test]
fn devices_are_told_apart_by_their_code_and_look_alike_names_are_said() {
    assert_eq!(clean_name("Desk\u{202E}CP\u{200B}  PC\n"), "DeskCP PC");
    assert_eq!(clean_name(&"x".repeat(200)).chars().count(), NAME_MOST);
    assert!(look_alike("Travel laptop", "Travel Iaptop"));
    assert!(look_alike("Desk PC", "Desk \u{0420}\u{0421}"));
    assert!(look_alike("Studio PC", "studio-pc"));
    assert!(!look_alike("Desk PC", "Studio PC"));
}

#[test]
fn the_lease_goes_to_one_device_and_prefers_the_one_running_vrchat() {
    let (me, other, gone) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
    let roster: BTreeSet<DeviceId> = [other].into();
    let view = |holder: Option<DeviceId>| lease::LeaseView { holder, expires_at: 0, version: 1, mine: holder == Some(me) };
    assert_eq!(lease_step(&view(None), 0, false, false, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(&view(Some(other)), LEASE_TTL_MS, false, false, &roster), LeaseStep::Follow(other));
    // A live holder is followed even when VRChat runs here: the holder gives it up (Yield), never taken over.
    assert_eq!(lease_step(&view(Some(other)), LEASE_TTL_MS, true, false, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(&view(Some(gone)), LEASE_TTL_MS, false, false, &roster), LeaseStep::Claim, "a device no longer a member");
    assert_eq!(lease_step(&view(Some(me)), LEASE_RENEW_LEFT - 1, false, false, &roster), LeaseStep::Hold { renew: true });
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, false, false, &roster), LeaseStep::Hold { renew: false });
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, false, true, &roster), LeaseStep::Yield, "VRChat runs on another device");
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, true, true, &roster), LeaseStep::Hold { renew: false });
}

/// Round 3 S12: a stale or repeated batch is not applied again; a gap or a new term reads the list again.
#[test]
fn stale_batches_are_not_applied_and_gaps_read_the_list_again() {
    let (what, p) = batch(None, 7, 1, false);
    assert_eq!(what, Batch::Apply { resync: true });
    let (what, p) = batch(Some(p), 7, 2, false);
    assert_eq!(what, Batch::Apply { resync: false });
    let (what, p2) = batch(Some(p), 7, 2, false);
    assert_eq!(what, Batch::Stale, "the same batch again");
    assert_eq!(p2, p);
    let (what, p) = batch(Some(p), 7, 1, false);
    assert_eq!(what, Batch::Stale, "an older one");
    let (what, p) = batch(Some(p), 7, 5, false);
    assert_eq!(what, Batch::Apply { resync: true });
    let (what, _) = batch(Some(p), 8, 1, false);
    assert_eq!(what, Batch::Apply { resync: true });
}

/// Round 3 S12: an acknowledgement covers the losses its batch carried, never one counted after it was made.
#[test]
fn a_late_acknowledgement_never_erases_a_newer_loss() {
    let mut f = Follower::new(Instant::now(), 1);
    assert!(f.owes(), "a new follower reads its list once");
    let snapshot = f.lost;
    f.acknowledged(1, snapshot);
    assert!(!f.owes());
    // A batch is made (nothing owed), and while it is in flight the queue overflows.
    let snapshot = f.lost;
    f.lost += 1;
    f.acknowledged(2, snapshot);
    assert!(f.owes(), "the overflow during the delivery is still owed");
}

/// Round 3 S11: a queue is one account's and one host session's; once closed (the role changed) nothing reaches it, and the
/// next account's queue is another.
#[test]
fn a_queue_belongs_to_one_account_and_dies_with_its_role() {
    let device = DeviceKey::generate().id();
    let old = HostQueue::new("usr_a", 1);
    old.add_for_tests(device);
    old.push(Forward::Message("a".into()));
    assert_eq!(old.items(), 1);
    old.close();
    let new = HostQueue::new("usr_b", 2);
    new.add_for_tests(device);
    // A producer still holding the old queue: nothing reaches the closed one, nothing reaches the new one.
    old.push(Forward::Message("old account's".into()));
    assert_eq!((old.items(), old.followers()), (0, 0));
    assert_eq!(new.items(), 0);
    for _ in 0..(FORWARD_MOST + 3) {
        new.push(Forward::Message("b".into()));
    }
    assert_eq!(new.items(), FORWARD_MOST, "bounded");
}

#[test]
fn notifications_are_deduplicated_by_vrchat_s_id_and_presence_never() {
    let offline = r#"{"type":"friend-offline","content":"{\"userId\":\"usr_a\"}"}"#;
    assert_eq!(notification_id(offline), None);
    let invite = r#"{"type":"notification","content":"{\"id\":\"not_1\",\"type\":\"invite\"}"}"#;
    let again = r#"{"type":"notification","content":"{\"type\":\"invite\",\"id\":\"not_1\"}"}"#;
    assert_eq!(notification_id(invite), notification_id(again));
    let mut n = Notified::default();
    assert!(n.first(notification_id(invite).unwrap()));
    assert!(!n.first(notification_id(again).unwrap()));
    // Newer ids sort lower here: the oldest go first (S17), so the newest, lowest-sorting one is still known.
    for i in 0..(NOTIFIED_MOST * 2) {
        n.first(format!("{:08}", 10_000_000 - i));
    }
    assert!(n.len() <= NOTIFIED_MOST);
    for i in (NOTIFIED_MOST * 2 - 10)..(NOTIFIED_MOST * 2) {
        assert!(!n.first(format!("{:08}", 10_000_000 - i)), "a recent id forgotten: {i}");
    }
}

#[test]
fn batches_are_capped_by_their_serialized_size() {
    let mut items: VecDeque<Forward> = VecDeque::new();
    for _ in 0..100 {
        items.push_back(Forward::Message("\"".repeat(1000)));
    }
    let (m, _, dropped) = take_batch(&mut items);
    let size = serde_json::to_vec(&Events { v: 1, user: "usr_a".into(), term: u64::MAX, seq: u64::MAX, m: m.clone(), up: Some(true), resync: true }).unwrap().len();
    assert!(size <= EVENT_MOST, "{size}");
    assert!(!m.is_empty() && !items.is_empty() && !dropped);
    let mut big: VecDeque<Forward> = [Forward::Message("x".repeat(EVENT_MOST)), Forward::Message("small".into())].into();
    let (m, _, dropped) = take_batch(&mut big);
    assert_eq!(m, ["small"]);
    assert!(dropped);
}

#[test]
fn the_diagnostics_file_never_passes_its_cap() {
    let dir = orbiters_core::paths::local_data_root().join(format!("ends-cap-{}", random_hex()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vrchat-session-ends.jsonl");
    std::fs::create_dir_all(path.with_extension("jsonl.1")).unwrap();
    std::fs::write(path.with_extension("jsonl.1").join("held"), b"x").unwrap();
    let line = "y".repeat(100);
    let mut written = 0;
    for _ in 0..100 {
        written += usize::from(append_capped(&path, &line, 1000));
    }
    assert!(std::fs::metadata(&path).unwrap().len() <= 1000);
    assert!(written < 100);
    std::fs::remove_dir_all(path.with_extension("jsonl.1")).unwrap();
    assert!(append_capped(&path, &line, 1000));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_wire_bodies_read_back_and_the_answer_never_holds_a_session() {
    let ask = Ask { v: 1, last: Some("usr_test".into()), request: random_hex() };
    assert_eq!(serde_json::from_slice::<Ask>(&serde_json::to_vec(&ask).unwrap()).unwrap(), ask);
    for answer in [Answer::Coming, Answer::Asked, Answer::No, Answer::NoSession, Answer::OtherAccount, Answer::Off] {
        let bytes = serde_json::to_vec(&answer).unwrap();
        assert!(bytes.len() <= 64, "an answer is small and holds no session");
        assert_eq!(serde_json::from_slice::<Answer>(&bytes).unwrap(), answer);
    }
    let give = Give { v: 1, request: random_hex(), user: "usr_test".into(), sealed: "x".repeat(2000) };
    assert!(serde_json::to_vec(&give).unwrap().len() <= wire::SESSION_GIVE.max_request as usize);
}

#[test]
fn a_session_s_end_is_recorded_with_what_this_device_knows_and_nothing_personal() {
    let end = SessionEnd { call: "GET /auth/user".into(), status: 401, class: "unauthorized_confirmed", signed_in_for_s: Some(3600), origin: "device", user: Some("usr_secret".into()) };
    let around = Around { others_signed_in: Some(1), others: Some(2), other_signed_in_s_before: Some(12), role: "follower" };
    record_end(&end, &around);
    let ends = ENDS.lock().unwrap();
    let line = ends.iter().rev().find(|l| l["origin"] == "device" && l["devices"]["role"] == "follower").expect("recorded").to_string();
    assert!(line.contains("\"others_signed_in\":1") && !line.contains("usr_secret"));
}

#[test]
fn no_holds_an_hour_and_unanswered_questions_expire() {
    let mut c = consents();
    let now = Instant::now();
    c.decide("laptop", "r1", "usr_a", "", "X", false, false, now);
    c.refuse("laptop", now);
    assert_eq!(c.decide("laptop", "r2", "usr_a", "", "X", false, false, now + Duration::from_secs(60)), Decision::Refuse);
    assert_eq!(c.decide("laptop", "r2", "usr_a", "", "X", false, false, now + NO_LIFE + Duration::from_secs(1)), Decision::AskThePerson);
    c.decide("other", "r9", "usr_a", "", "X", false, false, now + NO_LIFE + PROMPT_LIFE + Duration::from_secs(2));
    assert_eq!(c.asks.iter().map(|q| q.device.as_str()).collect::<Vec<_>>(), ["other"]);
}

#[test]
fn a_device_that_left_the_roster_loses_what_holds_in_this_run() {
    let mut c = consents();
    let now = Instant::now();
    c.decide("laptop", "r1", "usr_a", "", "X", false, false, now);
    c.decide("studio", "r1", "usr_a", "", "X", false, false, now);
    c.keep_only(&["studio".to_string()].into());
    assert!(c.asks.iter().all(|q| q.device == "studio") && !c.asks.is_empty());
}

/// S06: what is kept belongs to this device's key and the devices' log: another key (Start again) or another log reads none.
#[test]
fn kept_consent_is_bound_to_this_device_s_key_and_log() {
    let scope = Scope { account: "test/kept-binding".into(), device: "key-1".into(), genesis: "g-1".into() };
    let kept = mutate(&scope, |k| {
        k.grants.insert(grant_key("laptop", "usr_a"), Grant::Always);
    })
    .unwrap();
    assert_eq!(load(&scope).unwrap(), kept);
    assert!(load(&Scope { device: "key-2".into(), ..scope.clone() }).unwrap().grants.is_empty(), "a new key");
    assert!(load(&Scope { genesis: "g-2".into(), ..scope.clone() }).unwrap().grants.is_empty(), "a start over");
}

/// Round 3 S07: writers at the same time (a sign-out's refusal, grants, revocations from several threads) lose nothing: each
/// change is applied to the newest store.
#[test]
fn concurrent_writers_of_the_store_lose_nothing() {
    let scope = Scope { account: "test/concurrent".into(), device: "concurrent-key".into(), genesis: "g".into() };
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let scope = scope.clone();
            std::thread::spawn(move || {
                for i in 0..40 {
                    mutate(&scope, |k| {
                        k.grants.insert(grant_key(&format!("device-{t}-{i}"), "usr_a"), Grant::Always);
                        std::thread::yield_now();
                    })
                    .unwrap();
                }
                if t == 0 {
                    mutate(&scope, |k| k.no_asking = true).unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let kept = load(&scope).unwrap();
    assert_eq!(kept.grants.len(), 8 * 40);
    assert!(kept.no_asking);
    assert_eq!(kept.version, 8 * 40 + 1);
}
