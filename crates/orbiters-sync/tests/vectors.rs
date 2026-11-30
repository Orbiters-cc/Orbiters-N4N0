//! The shared test vector of protocol v2 (`contracts/TestVectors~/n4n0-devices.json`): bytes this crate made, which the server's
//! JavaScript (`services/n4n0/devices`, test `n4n0DevicesVectors.test.js`) must read, hash and verify the same way. This test checks
//! the committed file against this crate; `VECTORS_OUT=<path>` writes a fresh one (test keys only, never real ones).

use orbiters_sync::enc::Enc;
use orbiters_sync::ids::{b64u, from_b64u};
use orbiters_sync::keys::{DeviceKey, Ring};
use orbiters_sync::log::{Chain, Ctx, Entry, Op};
use orbiters_sync::pairing::{self, Session};
use orbiters_sync::server::reset_answer_bytes;
use orbiters_sync::wire::{Envelope, Item, Verdict};
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../contracts/TestVectors~/n4n0-devices.json");

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 7 }
}

fn make() -> Value {
    orbiters_sync::keys::seed_for_tests(Some(20261130));
    let ctx = ctx();
    let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
    let ring0 = Ring::first();
    let g = Entry::make(&ctx, &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1_700_000_000_000, Some(ring0.commit(&ctx)));
    let mut chain = Chain::start(&ctx, &g).unwrap();
    // A pairing of b by a.
    let sid = [9u8; 16];
    let (opening, nonce) = (*orbiters_sync::keys::random32(), *orbiters_sync::keys::random32());
    let commit = pairing::commitment(&ctx, &sid, &a.id(), &b.id(), &opening);
    let t = pairing::transcript(&ctx, &sid, &a.id(), &b.id(), "Test laptop", "windows", &commit, &nonce, &opening);
    let confirm = pairing::confirm(&ctx, &b, &t);
    let session = Session { id: sid, new_device: b.id(), name: "Test laptop".into(), platform: "windows".into(), approver: Some(a.id()), commit: Some(commit), nonce: Some(nonce), opening: Some(opening), confirm: Some(confirm), state: pairing::PairState::ConfirmedNew };
    let add = Entry::make(&ctx, &a, 1, chain.head_hash, Op::Add, b.id(), Some(t), 0, 1_700_000_001_000, None);
    chain.extend(&add).unwrap();
    let env_b = Envelope::make(&ctx, &a, &chain, &ring0, &b.id(), Some(t)).unwrap();
    let item = Item::seal(&ctx, &b, &chain, &ring0, "alert", "0123456789abcdef0123456789abcdef", 1_700_000_002_000_000, 1_700_086_400_000, Some(b"{\"hello\":1}")).unwrap();
    let tomb = Item::seal(&ctx, &b, &chain, &ring0, "alert", "fedcba9876543210fedcba9876543210", 1_700_000_003_000_000, 1_700_086_400_000, None).unwrap();
    let ring1 = ring0.next();
    let rm = Entry::make(&ctx, &b, 2, chain.head_hash, Op::Remove, a.id(), None, 1, 1_700_000_004_000, Some(ring1.commit(&ctx)));
    chain.extend(&rm).unwrap();
    let env_rm = Envelope::make(&ctx, &b, &chain, &ring1, &b.id(), None).unwrap();
    let reset_sig = b.sign(&reset_answer_bytes(&ctx, &chain.genesis, false));
    json!({
        "about": "N4N0 devices protocol v2 (Docs/n4n0-devices.md): made by orbiters-sync tests/vectors.rs with test keys; checked by it and by the server's n4n0DevicesVectors.test.js.",
        "enc": { "parts": "Enc::new(\"t\").str(\"é\").u64(7).u32(1).flag(true).opt(None)", "hash": b64u(&Enc::new("t").str("é").u64(7).u32(1).flag(true).opt(None).hash()) },
        "ctx": ctx,
        "keys": { "a": { "id": a.id(), "secret": b64u(&*a.to_bytes()) }, "b": { "id": b.id(), "secret": b64u(&*b.to_bytes()) } },
        "entries": [g, add, rm],
        "hashes": chain.hashes.iter().map(|h| b64u(h)).collect::<Vec<_>>(),
        "envelopes": { "add": env_b, "remove": env_rm },
        "items": [item, tomb],
        "pairing": { "session": session, "commit": b64u(&commit), "transcript": b64u(&t), "code": pairing::code(&t) },
        "reset_answer": { "genesis": b64u(&chain.genesis), "accept": false, "sig": b64u(&reset_sig) },
    })
}

#[test]
fn the_shared_vector_holds_for_this_crate() {
    if let Ok(out) = std::env::var("VECTORS_OUT") {
        std::fs::write(out, serde_json::to_string_pretty(&make()).unwrap() + "\n").unwrap();
    }
    let v: Value = serde_json::from_str(&std::fs::read_to_string(FILE).expect("the vector file")).unwrap();
    let ctx: Ctx = serde_json::from_value(v["ctx"].clone()).unwrap();
    assert_eq!(v["enc"]["hash"], b64u(&Enc::new("t").str("é").u64(7).u32(1).flag(true).opt(None).hash()));
    let entries: Vec<Entry> = serde_json::from_value(v["entries"].clone()).unwrap();
    let chain = Chain::from_entries(&ctx, &entries).expect("the log verifies");
    let hashes: Vec<String> = serde_json::from_value(v["hashes"].clone()).unwrap();
    assert_eq!(chain.hashes.iter().map(|h| b64u(h)).collect::<Vec<_>>(), hashes);
    let secret = |who: &str| DeviceKey::from_bytes(&from_b64u(v["keys"][who]["secret"].as_str().unwrap()).unwrap().try_into().unwrap());
    let b = secret("b");
    let add: Envelope = serde_json::from_value(v["envelopes"]["add"].clone()).unwrap();
    let t: [u8; 32] = from_b64u(v["pairing"]["transcript"].as_str().unwrap()).unwrap().try_into().unwrap();
    let at_add = Chain::from_entries(&ctx, &entries[..2]).unwrap();
    let ring = add.open(&at_add, &b, Some(&t)).expect("the add envelope opens");
    assert!(at_add.ring_matches(&ring));
    let rm: Envelope = serde_json::from_value(v["envelopes"]["remove"].clone()).unwrap();
    let ring1 = rm.open(&chain, &b, None).expect("the remove envelope opens");
    assert!(chain.ring_matches(&ring1));
    let items: Vec<Item> = serde_json::from_value(v["items"].clone()).unwrap();
    assert!(matches!(items[0].judge(&chain, &ring1), Verdict::Valid(Some(ref p)) if &***p == b"{\"hello\":1}"));
    assert_eq!(items[1].judge(&chain, &ring1), Verdict::Valid(None));
    let s: Session = serde_json::from_value(v["pairing"]["session"].clone()).unwrap();
    assert_eq!(orbiters_sync::mem::session_transcript(&ctx, &s), Some(t));
    assert_eq!(v["pairing"]["code"], pairing::code(&t));
    assert!(pairing::confirmed(&ctx, &s.new_device, &t, &s.confirm.unwrap()));
}
