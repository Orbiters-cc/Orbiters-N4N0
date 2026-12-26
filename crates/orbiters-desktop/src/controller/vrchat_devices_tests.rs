//! The pure parts of VRChat across the member's devices (sync 1130 S): sealing, the consent machine and its store and marks
//! (real files in the test process's own folders), codes and conflicts, the lease, event batches and acknowledgements, queues,
//! notification ids, the diagnostics' hard cap. The end-to-end tests over two real controllers and the real link are
//! `vrchat_devices_e2e.rs` (beside F's actor tests).

use super::*;
use orbiters_sync::keys::DeviceKey;

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 5 }
}

/// A scope of its own (a new device key): its store in memory, its marks in this test process's folders.
fn scope() -> StoreKey {
    StoreKey { account: "test/unit".into(), device: format!("key-{}", random_hex()), genesis: "g-1".into() }
}

fn machine() -> Machine {
    Machine::start(scope())
}

fn asks(m: &mut Machine) -> Vec<Question> {
    m.view(Instant::now()).0
}

/// The device's question up, answered as shown.
fn answer(m: &mut Machine, device: &str, consent: Consent) -> bool {
    let q = asks(m).into_iter().find(|q| q.device == device).expect("a question is up");
    let q = m.take(&q.id, &q.code, &clean_name(&q.user_name), Instant::now()).expect("the live question");
    m.answer(&q, consent, Instant::now())
}

fn entry(m: &Machine, device: &str, user: &str) -> Option<Entry> {
    load(&m.scope).unwrap().entries.get(&grant_key(device, user)).cloned()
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

/// S02 / round 5: every state is the store's: asked, this time (for that request and account), always (that account),
/// revoked; each transition written and read back.
#[test]
fn consent_is_one_state_per_device_and_account_and_lives_in_the_store() {
    let mut m = machine();
    let now = Instant::now();
    assert_eq!(m.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson);
    assert!(matches!(entry(&m, "laptop", "usr_a"), Some(Entry::Asked { .. })), "asked, in the store");
    assert_eq!(m.decide("laptop", "r1", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson);
    assert_eq!(asks(&mut m).len(), 1, "asked once a request");
    assert!(answer(&mut m, "laptop", Consent::ThisTime));
    assert!(matches!(entry(&m, "laptop", "usr_a"), Some(Entry::ThisTime { ref request, .. }) if request == "r1"));
    assert_eq!(m.decide("laptop", "r1", "usr_b", "Bob", "CODE", false, false, now), Decision::AskThePerson, "another account");
    assert_eq!(m.decide("laptop", "r2", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson, "another request");
    // The question for r2 replaced the This time of r1: it is gone.
    assert!(!m.still("laptop", "usr_a", "r1", Decision::Once));
    assert!(answer(&mut m, "laptop", Consent::ThisTime));
    assert_eq!(m.decide("laptop", "r2", "usr_a", "Alice", "CODE", false, false, now), Decision::Once);
    assert!(m.still("laptop", "usr_a", "r2", Decision::Once));
    assert!(m.consume("laptop", "usr_a", "r2"));
    assert_eq!(entry(&m, "laptop", "usr_a"), None, "consumed, written");
    assert_eq!(m.decide("laptop", "r9", "usr_a", "Alice", "CODE", false, false, now), Decision::AskThePerson);
    assert!(answer(&mut m, "laptop", Consent::Always));
    assert_eq!(m.decide("laptop", "r10", "usr_a", "Alice", "CODE", false, false, now), Decision::Always);
    assert_eq!(m.decide("laptop", "r10", "usr_b", "Bob", "CODE", false, false, now), Decision::AskThePerson, "Always is for that account");
    assert!(m.revoke("laptop"));
    assert!(matches!(entry(&m, "laptop", "usr_a"), Some(Entry::Revoked { .. })), "a tombstone, not absence");
    assert!(!m.still("laptop", "usr_a", "r10", Decision::Always));
}

/// Round 5, blocker 5: after "Ask each time" (Always taken back), a new question answered "This time" works; a later
/// revocation ends it.
#[test]
fn this_time_after_a_revocation_works_and_a_later_revocation_ends_it() {
    let mut m = machine();
    let now = Instant::now();
    m.decide("laptop", "r1", "usr_a", "Alice", "C", false, false, now);
    assert!(answer(&mut m, "laptop", Consent::Always));
    assert!(m.revoke("laptop"));
    assert_eq!(m.decide("laptop", "r2", "usr_a", "Alice", "C", false, false, now), Decision::AskThePerson);
    assert!(answer(&mut m, "laptop", Consent::ThisTime));
    let Some(Entry::ThisTime { gen, .. }) = entry(&m, "laptop", "usr_a") else { panic!("this time") };
    assert_eq!(m.decide("laptop", "r2", "usr_a", "Alice", "C", false, false, now), Decision::Once);
    assert!(m.still("laptop", "usr_a", "r2", Decision::Once), "the tombstone before it does not block it");
    assert!(m.revoke("laptop"));
    let Some(Entry::Revoked { gen: later }) = entry(&m, "laptop", "usr_a") else { panic!("revoked") };
    assert!(later > gen);
    assert!(!m.still("laptop", "usr_a", "r2", Decision::Once), "a later revocation ends it");
}

/// Round 3 S02: a press answers only the live question it was made on, with the code and account it showed; ids are random.
#[test]
fn a_press_on_another_question_or_on_what_was_not_shown_answers_nothing() {
    let now = Instant::now();
    let mut before = machine();
    before.decide("laptop", "r1", "usr_a", "Alice", "AAAA", false, false, now);
    let old = asks(&mut before)[0].id.clone();
    let mut after = machine();
    after.decide("studio", "r2", "usr_a", "Alice", "AAAA", false, false, now);
    let id = asks(&mut after)[0].id.clone();
    assert_ne!(id, old, "a question of the share before never matches");
    assert!(after.take(&old, "AAAA", "Alice", now).is_none());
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
    let mut m = machine();
    assert_eq!(m.decide("laptop", "r1", "usr_a", "Alice", "X", false, true, Instant::now()), Decision::Refuse);
    assert!(asks(&mut m).is_empty(), "nothing to approve");
}

/// Round 3 S06: an unreadable store gives and takes nothing; Reset starts it again.
#[test]
fn an_unreadable_store_refuses_everything() {
    let s = scope();
    UNREADABLE.lock().unwrap().insert(s.device.clone());
    let mut m = Machine::start(s.clone());
    assert_eq!(m.trouble(), Some(Trouble::Store));
    assert_eq!(m.decide("laptop", "r1", "usr_a", "Alice", "X", false, false, Instant::now()), Decision::Refuse);
    assert!(!m.still("laptop", "usr_a", "r1", Decision::Once) && !m.takes());
    assert!(m.reset());
    assert!(m.trouble().is_none() && !m.takes(), "a reset takes nothing until a sign-in here");
}

/// Round 5, blocker 1: a revocation the store refused leaves its marks (real files, two places); a start while the store still
/// refuses keeps them (the start never deletes marks: only a revocation read back does); a start once the store works takes
/// every Always back and only then removes them.
#[test]
fn a_revocation_s_marks_outlive_every_start_until_it_reads_back() {
    let s = scope();
    let mut m = Machine::start(s.clone());
    m.decide("laptop", "r1", "usr_a", "Alice", "C", false, false, Instant::now());
    assert!(answer(&mut m, "laptop", Consent::Always));
    m.decide("studio", "r1", "usr_a", "Alice", "C", false, false, Instant::now());
    assert!(answer(&mut m, "studio", Consent::Always));
    FAIL_KEPT.lock().unwrap().insert(s.device.clone());
    assert!(!m.revoke("laptop"));
    assert_eq!(marked(&s).map(|ids| !ids.is_empty()), Ok(true));
    for dir in mark_dirs(&s) {
        assert!(dir.join("revoking").is_file(), "both places: {dir:?}");
    }
    drop(m);
    // The app starts again while the store still refuses: nothing held, the marks stay.
    let again = Machine::start(s.clone());
    assert!(again.kept().is_none());
    assert_eq!(marked(&s).map(|ids| !ids.is_empty()), Ok(true));
    drop(again);
    // The store works again: every Always is taken back, and only then the marks go.
    FAIL_KEPT.lock().unwrap().remove(&s.device);
    let back = Machine::start(s.clone());
    assert!(back.kept().is_some());
    assert!(matches!(entry(&back, "laptop", "usr_a"), Some(Entry::Revoked { .. })));
    assert!(matches!(entry(&back, "studio", "usr_a"), Some(Entry::Revoked { .. })), "every Always");
    assert_eq!(marked(&s).map(|ids| !ids.is_empty()), Ok(false));
}

/// A device stopped that was never let anything, the store refusing it: the marks alone say whom, and a start keeps to them.
#[test]
fn a_device_stopped_with_nothing_let_before_stays_stopped() {
    let s = scope();
    let mut m = Machine::start(s.clone());
    assert!(m.lets("laptop"));
    FAIL_KEPT.lock().unwrap().insert(s.device.clone());
    assert!(!m.revoke("laptop"));
    drop(m);
    FAIL_KEPT.lock().unwrap().remove(&s.device);
    let mut back = Machine::start(s.clone());
    assert!(back.lets("studio") && !back.lets("laptop"));
    assert!(back.reset() && !back.lets("laptop"), "a Reset lets nothing that was stopped");
    assert!(back.allow("laptop") && back.lets("laptop"));
    assert!(Machine::start(s).lets("laptop"));
}

/// Round 5, blocker 1: the marks of two keys never share a file, however alike their names; a mark's place that cannot be
/// read is unknown, and unknown holds nothing.
#[test]
fn marks_are_one_scope_s_and_an_unreadable_place_holds_nothing() {
    let a = StoreKey { account: "test/unit".into(), device: format!("{}{}", "A".repeat(30), random_hex()), genesis: "g".into() };
    let b = StoreKey { device: format!("{}probe", a.device), ..a.clone() };
    assert_ne!(mark_dirs(&a), mark_dirs(&b));
    assert!(mark_set(&b, &BTreeSet::new()).is_some());
    assert_eq!(marked(&a), Ok(vec![]), "another key's mark is not this one's");
    mark_clear(&b).unwrap();
    // The place of a's marks is a file: whether a mark is there cannot be read.
    let [dir, _] = mark_dirs(&a);
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::write(&dir, b"in the way").unwrap();
    assert!(marked(&a).is_err());
    let m = Machine::start(a.clone());
    assert_eq!(m.trouble(), Some(Trouble::Marks));
    assert!(m.kept().is_none());
    std::fs::remove_file(&dir).unwrap();
}

/// Round 5, blocker 2: a revocation not kept stays authoritative through any later write (it is applied again in it), and
/// nothing is held meanwhile.
#[test]
fn a_pending_revocation_survives_an_unrelated_write() {
    let s = scope();
    let mut m = Machine::start(s.clone());
    m.decide("laptop", "r1", "usr_a", "Alice", "C", false, false, Instant::now());
    assert!(answer(&mut m, "laptop", Consent::Always));
    FAIL_KEPT.lock().unwrap().insert(s.device.clone());
    assert!(!m.revoke("laptop"));
    assert!(m.pending() && m.kept().is_none());
    assert_eq!(m.decide("laptop", "r2", "usr_a", "Alice", "C", false, false, Instant::now()), Decision::Refuse);
    FAIL_KEPT.lock().unwrap().remove(&s.device);
    // An unrelated write (a sign-out's refusal): it carries the revocation.
    assert!(m.set_no_asking(true));
    assert!(!m.pending());
    assert!(matches!(entry(&m, "laptop", "usr_a"), Some(Entry::Revoked { .. })));
    assert!(!m.kept().unwrap().always("laptop", "usr_a"));
}

/// Round 3 S06/S07: the store's changes re-read the newest store; another key's or log's store is not this one's.
#[test]
fn the_store_keeps_every_change_and_revocations_as_tombstones() {
    let s = scope();
    mutate(&s, |k| {
        k.entries.insert(grant_key("laptop", "usr_a"), Entry::Always { gen: NEW });
    })
    .unwrap();
    mutate(&s, |k| k.no_asking = true).unwrap();
    mutate(&s, |k| {
        k.entries.insert(grant_key("laptop", "usr_a"), Entry::Revoked { gen: NEW });
    })
    .unwrap();
    let back = load(&s).unwrap();
    assert!(back.no_asking, "the refusal held through the later write");
    assert_eq!(back.entries.get(&grant_key("laptop", "usr_a")), Some(&Entry::Revoked { gen: 3 }), "a tombstone with its generation");
    assert_eq!(back.version, 3);
    assert!(load(&StoreKey { genesis: "g-2".into(), ..s.clone() }).unwrap().entries.is_empty(), "a start over");
    assert!(load(&StoreKey { device: "another key".into(), ..s.clone() }).unwrap().entries.is_empty(), "a new key");
    FAIL_KEPT.lock().unwrap().insert(s.device.clone());
    assert!(mutate(&s, |k| k.no_asking = false).is_err());
    FAIL_KEPT.lock().unwrap().remove(&s.device);
    assert!(load(&s).unwrap().no_asking, "nothing assumed changed by a failed write");
}

/// Round 3 S16: questions and No's are bounded.
#[test]
fn histories_are_bounded() {
    let mut m = machine();
    let now = Instant::now();
    for i in 0..300 {
        m.decide(&format!("device-{i}"), "r", "usr_a", "Alice", "X", false, false, now);
    }
    assert!(asks(&mut m).len() <= QUESTIONS_MOST);
    for _ in 0..300 {
        let q = asks(&mut m).into_iter().next();
        let Some(q) = q else { break };
        let q = m.take(&q.id, &q.code, &clean_name(&q.user_name), now).unwrap();
        m.answer(&q, Consent::No, now);
    }
    assert!(asks(&mut m).is_empty());
}

#[test]
fn no_holds_an_hour_and_unanswered_questions_expire() {
    let mut m = machine();
    let now = Instant::now();
    m.decide("laptop", "r1", "usr_a", "", "X", false, false, now);
    assert!(answer(&mut m, "laptop", Consent::No));
    assert_eq!(m.decide("laptop", "r2", "usr_a", "", "X", false, false, now + Duration::from_secs(60)), Decision::Refuse);
    assert_eq!(m.decide("laptop", "r2", "usr_a", "", "X", false, false, now + NO_LIFE + Duration::from_secs(1)), Decision::AskThePerson);
    m.decide("other", "r9", "usr_a", "", "X", false, false, now + NO_LIFE + PROMPT_LIFE + Duration::from_secs(2));
    let shown: Vec<String> = m.view(now + NO_LIFE + PROMPT_LIFE + Duration::from_secs(2)).0.into_iter().map(|q| q.device).collect();
    assert_eq!(shown, ["other"]);
}

#[test]
fn a_device_that_left_the_roster_is_revoked_and_its_question_goes() {
    let mut m = machine();
    let now = Instant::now();
    m.decide("laptop", "r1", "usr_a", "", "X", false, false, now);
    assert!(answer(&mut m, "laptop", Consent::Always));
    m.decide("studio", "r1", "usr_a", "", "X", false, false, now);
    m.departed(&["laptop".to_string(), "studio".to_string()]);
    assert!(asks(&mut m).is_empty());
    assert!(matches!(entry(&m, "laptop", "usr_a"), Some(Entry::Revoked { .. })));
}

/// Round 3 S07: writers at the same time lose nothing: each change is applied to the newest store.
#[test]
fn concurrent_writers_of_the_store_lose_nothing() {
    let s = scope();
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let s = s.clone();
            std::thread::spawn(move || {
                for i in 0..40 {
                    mutate(&s, |k| {
                        k.entries.insert(grant_key(&format!("device-{t}-{i}"), "usr_a"), Entry::Always { gen: NEW });
                        std::thread::yield_now();
                    })
                    .unwrap();
                }
                if t == 0 {
                    mutate(&s, |k| k.no_asking = true).unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let kept = load(&s).unwrap();
    assert_eq!(kept.entries.len(), 8 * 40);
    assert!(kept.no_asking);
    assert_eq!(kept.version, 8 * 40 + 1);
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

/// Round 5, blocker 7: a holder gives the lease up only to a fresh candidate, at most once in a while, and holds back from
/// taking it again for the candidate's chance.
#[test]
fn the_lease_goes_to_one_device_and_prefers_a_fresh_one_running_vrchat() {
    let (me, other, gone) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
    let roster: BTreeSet<DeviceId> = [other].into();
    let view = |holder: Option<DeviceId>| lease::LeaseView { holder, expires_at: 0, version: 1, mine: holder == Some(me) };
    let none = Preference { candidate: false, yielded_lately: false, holding_back: false, feed_down: false };
    let fresh = Preference { candidate: true, ..none };
    assert_eq!(lease_step(&view(None), 0, false, none, &roster), LeaseStep::Claim);
    assert_eq!(lease_step(&view(Some(other)), LEASE_TTL_MS, false, none, &roster), LeaseStep::Follow(other));
    assert_eq!(lease_step(&view(Some(other)), LEASE_TTL_MS, true, none, &roster), LeaseStep::Follow(other), "never taken over");
    assert_eq!(lease_step(&view(Some(gone)), LEASE_TTL_MS, false, none, &roster), LeaseStep::Claim, "a device no longer a member");
    assert_eq!(lease_step(&view(Some(me)), LEASE_RENEW_LEFT - 1, false, none, &roster), LeaseStep::Hold { renew: true });
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, false, none, &roster), LeaseStep::Hold { renew: false });
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, false, fresh, &roster), LeaseStep::Yield, "VRChat runs on another device");
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, true, fresh, &roster), LeaseStep::Hold { renew: false });
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, false, Preference { yielded_lately: true, ..fresh }, &roster), LeaseStep::Hold { renew: false }, "not again so soon");
    assert_eq!(lease_step(&view(None), 0, false, Preference { holding_back: true, ..fresh }, &roster), LeaseStep::Wait, "the candidate's chance");
    assert_eq!(lease_step(&view(None), 0, false, Preference { holding_back: true, ..none }, &roster), LeaseStep::Claim, "no candidate left");
    // Round 6: a host whose own VRChat feed is down gives the lease up, and does not take it while down.
    let down = Preference { feed_down: true, ..none };
    assert_eq!(lease_step(&view(Some(me)), LEASE_TTL_MS, true, down, &roster), LeaseStep::Yield);
    assert_eq!(lease_step(&view(None), 0, true, down, &roster), LeaseStep::Wait);
}

/// Round 5, blocker 6: a batch's identity and content are fixed once made: sent again unchanged until that very batch is
/// acknowledged; the follower acknowledges an applied batch again without applying it twice.
#[test]
fn a_batch_is_sent_again_unchanged_until_its_own_acknowledgement() {
    let mut f = Follower::new(Instant::now(), 1);
    f.push(Forward::Message("first".into()));
    let one = f.next_batch("usr_a", 7, false).unwrap();
    assert!(one.resync, "a new follower reads its list once");
    // The acknowledgement is lost; new messages arrive meanwhile.
    f.push(Forward::Message("second".into()));
    let again = f.next_batch("usr_a", 7, false).unwrap();
    assert_eq!(again, one, "the same batch, unchanged");
    assert!(!f.acknowledged(one.delivery, one.seq + 1), "an acknowledgement of another batch clears nothing");
    assert!(!f.acknowledged(one.delivery ^ 1, one.seq), "nor one of another subscription");
    assert!(f.acknowledged(one.delivery, one.seq));
    let two = f.next_batch("usr_a", 7, false).unwrap();
    assert_eq!((two.seq, two.m.clone(), two.resync), (one.seq + 1, vec!["second".to_string()], false));
    // The follower's side: the batch it applied, sent again, is stale (acknowledged again, not applied).
    let (what, p) = batch(None, 7, one.delivery, one.seq, one.resync);
    assert_eq!(what, Batch::Apply { resync: true });
    assert_eq!(batch(Some(p), 7, one.delivery, one.seq, false).0, Batch::Stale);
    assert_eq!(batch(Some(p), 7, one.delivery, one.seq + 1, false).0, Batch::Apply { resync: false });
    // A new subscription (a new delivery epoch) with sequence 1 again: applied, the list read again.
    assert_eq!(batch(Some(p), 7, one.delivery ^ 1, 1, false).0, Batch::Apply { resync: true });
    assert_ne!(Follower::new(Instant::now(), 1).delivery, f.delivery);
}

/// Round 3 S12: a gap or a new term reads the list again.
#[test]
fn stale_batches_are_not_applied_and_gaps_read_the_list_again() {
    let (what, p) = batch(None, 7, 1, 1, false);
    assert_eq!(what, Batch::Apply { resync: true });
    let (what, p) = batch(Some(p), 7, 1, 2, false);
    assert_eq!(what, Batch::Apply { resync: false });
    let (what, p2) = batch(Some(p), 7, 1, 2, false);
    assert_eq!(what, Batch::Stale, "the same batch again");
    assert_eq!(p2, p);
    let (what, p) = batch(Some(p), 7, 1, 1, false);
    assert_eq!(what, Batch::Stale, "an older one");
    let (what, p) = batch(Some(p), 7, 1, 5, false);
    assert_eq!(what, Batch::Apply { resync: true });
    let (what, _) = batch(Some(p), 8, 1, 1, false);
    assert_eq!(what, Batch::Apply { resync: true });
}

/// Round 3 S12: an acknowledgement covers the losses its batch carried, never one counted after it was made.
#[test]
fn a_late_acknowledgement_never_erases_a_newer_loss() {
    let mut f = Follower::new(Instant::now(), 1);
    let one = f.next_batch("usr_a", 1, false).unwrap();
    assert!(f.acknowledged(one.delivery, one.seq));
    assert!(!f.owes());
    f.push(Forward::Message("x".into()));
    let two = f.next_batch("usr_a", 1, false).unwrap();
    // While it is in flight, an overflow is counted.
    f.lost += 1;
    assert!(f.acknowledged(two.delivery, two.seq));
    assert!(f.owes(), "the overflow during the delivery is still owed");
}

/// Round 3 S11: a queue is one account's and one host session's; once closed nothing reaches it.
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
    let size = serde_json::to_vec(&Events { v: 1, user: "usr_a".into(), term: u64::MAX, delivery: u64::MAX, seq: u64::MAX, m: m.clone(), up: Some(true), resync: true, feed_down: true }).unwrap().len();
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
    let ack = json!({ "ok": true, "delivery": u64::MAX, "ack": u64::MAX }).to_string();
    assert!(ack.len() <= wire::HOST_EVENTS.max_reply as usize, "an acknowledgement fits the reply");
}

#[test]
fn a_session_s_end_is_recorded_with_what_this_device_knows_and_nothing_personal() {
    let end = SessionEnd { call: "GET /auth/user".into(), status: 401, class: "unauthorized_confirmed", signed_in_for_s: Some(3600), origin: "device", shared: true, user: Some("usr_secret".into()) };
    let around = Around { others_signed_in: Some(1), others: Some(2), other_signed_in_s_before: Some(12), role: "follower" };
    record_end(&end, &around);
    let ends = ENDS.lock().unwrap();
    let line = ends.iter().rev().find(|l| l["origin"] == "device" && l["devices"]["role"] == "follower").expect("recorded").to_string();
    assert!(line.contains("\"others_signed_in\":1") && line.contains("\"shared\":true") && !line.contains("usr_secret"));
}

/// Round 6: a host sends each follower a heartbeat when it has nothing else, at least every HEARTBEAT; it says when its own
/// VRChat feed is down.
#[test]
fn a_host_heartbeats_and_says_when_its_feed_is_down() {
    let mut f = Follower::new(Instant::now(), 1);
    let first = f.next_batch("usr_a", 1, false).unwrap();
    assert!(f.acknowledged(first.delivery, first.seq));
    assert!(f.next_batch("usr_a", 1, false).is_none(), "nothing due yet");
    std::thread::sleep(HEARTBEAT + Duration::from_millis(50));
    let beat = f.next_batch("usr_a", 1, false).expect("a heartbeat");
    assert!(beat.m.is_empty() && beat.seq == first.seq + 1 && !beat.feed_down);
    assert!(f.acknowledged(beat.delivery, beat.seq));
    let down = f.next_batch("usr_a", 1, true).expect("said at once");
    assert!(down.feed_down);
}

/// Round 6 (F): a mark whose revocation the store read back no longer counts, even when it cannot be deleted; the probe
/// never leaves more than one file of its own.
#[cfg(windows)]
#[test]
fn a_handled_mark_that_cannot_be_deleted_no_longer_counts() {
    use std::os::windows::fs::OpenOptionsExt;
    let s = scope();
    let mut m = Machine::start(s.clone());
    m.decide("laptop", "r1", "usr_a", "Alice", "C", false, false, Instant::now());
    assert!(answer(&mut m, "laptop", Consent::Always));
    m.decide("studio", "r1", "usr_a", "Alice", "C", false, false, Instant::now());
    assert!(answer(&mut m, "studio", Consent::Always));
    FAIL_KEPT.lock().unwrap().insert(s.device.clone());
    assert!(!m.revoke("laptop"));
    // Both marks held open (no one may delete them), then the store works again and the revocation reads back.
    let held: Vec<std::fs::File> = mark_dirs(&s).iter().map(|d| std::fs::OpenOptions::new().read(true).share_mode(1).open(d.join("revoking")).unwrap()).collect();
    FAIL_KEPT.lock().unwrap().remove(&s.device);
    assert!(m.set_no_asking(false));
    assert!(m.kept().is_some(), "an undeletable handled mark does not close the machine");
    drop(m);
    // A start with the marks still there (undeletable): handled, so not taken for a lost revocation.
    for _ in 0..20 {
        let again = Machine::start(s.clone());
        assert!(again.kept().is_some_and(|k| k.always("studio", "usr_a")), "Always of another device taken back by an obsolete mark");
    }
    for d in mark_dirs(&s) {
        let files = std::fs::read_dir(&d).unwrap().count();
        assert!(files <= 2, "files accumulate in {d:?}: {files}");
    }
    drop(held);
    let last = Machine::start(s.clone());
    assert!(last.kept().is_some());
    assert_eq!(marked(&s), Ok(vec![]), "deleted once it can be");
}
