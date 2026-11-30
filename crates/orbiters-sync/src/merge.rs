//! What an item holds once opened, and how two versions of it become one: sets grow, tombstones win, registers are
//! last-writer-wins by the hybrid clock. Every rule is commutative, associative and idempotent, so devices that saw the same
//! versions in any order hold the same thing. No CRDT library: three rules are enough.

use crate::hlc::Hlc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An item's plaintext.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    /// What the item is about, as the devices know it ("boop:<id>", a watch's key…): the server sees only its keyed hash.
    pub source: String,
    pub hlc: Hlc,
    /// A tombstone: hidden, removed.
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub body: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Once there, always there (until it expires): a dismissed boop or notification.
    GrowOnly,
    /// Last writer wins, but a tombstone always beats a live version: an invite received, then hidden.
    Tombstone,
    /// Last writer wins, a deletion included: a friend alert changed, fired or stopped; a device's addressing info.
    Register,
}

/// The rule of each kind (unknown kinds: last writer wins).
pub fn rule(kind: &str) -> Rule {
    match kind {
        "dismissed" => Rule::GrowOnly,
        "invite" => Rule::Tombstone,
        _ => Rule::Register,
    }
}

/// The one record two versions make.
pub fn merge(rule: Rule, a: &Record, b: &Record) -> Record {
    let newer = if b.hlc > a.hlc { b } else { a };
    let older = if b.hlc < a.hlc { b } else { a };
    match rule {
        // Either is the same fact; the first is kept (the outcome does not depend on the order, and saying it again writes nothing).
        Rule::GrowOnly => Record { deleted: false, ..older.clone() },
        Rule::Tombstone => match (a.deleted, b.deleted) {
            (true, false) => a.clone(),
            (false, true) => b.clone(),
            // Hidden twice: one total order, so the outcome is the same whatever the order of arrival: a hide that also went to
            // VRChat (`at_vrchat`) first (review S09: that it was done is never lost), then the first one (hiding again writes
            // nothing).
            (true, true) => {
                let rank = |r: &Record| (!r.body["at_vrchat"].as_bool().unwrap_or(false), r.hlc.clone());
                if rank(a) <= rank(b) { a.clone() } else { b.clone() }
            }
            (false, false) => newer.clone(),
        },
        Rule::Register => newer.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(ms: u64, device: &str, deleted: bool, body: Value) -> Record {
        Record { v: 1, source: "s".into(), hlc: Hlc { ms, counter: 0, device: device.into() }, deleted, body }
    }

    #[test]
    fn every_rule_gives_the_same_outcome_in_any_order_and_twice() {
        let versions = [rec(10, "A", false, json!(1)), rec(20, "B", true, json!(2)), rec(30, "A", false, json!(3)), rec(30, "B", false, json!(4))];
        for rule in [Rule::GrowOnly, Rule::Tombstone, Rule::Register] {
            let forward = versions.iter().skip(1).fold(versions[0].clone(), |acc, v| merge(rule, &acc, v));
            let backward = versions.iter().rev().skip(1).fold(versions[3].clone(), |acc, v| merge(rule, &acc, v));
            assert_eq!(forward, backward, "{rule:?}");
            assert_eq!(merge(rule, &forward, &forward), forward);
        }
    }

    #[test]
    fn every_order_of_hides_and_receipts_gives_one_outcome() {
        let versions = [
            rec(10, "A", true, json!({ "at_vrchat": false })),
            rec(20, "B", true, json!({ "at_vrchat": true })),
            rec(30, "A", true, json!({ "at_vrchat": false })),
            rec(25, "C", false, json!("received")),
        ];
        let mut outcomes = std::collections::BTreeSet::new();
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    for d in 0..4 {
                        let order = [a, b, c, d];
                        if (0..4).any(|i| !order.contains(&i)) {
                            continue;
                        }
                        for rule in [Rule::GrowOnly, Rule::Tombstone, Rule::Register] {
                            let out = order[1..].iter().fold(versions[order[0]].clone(), |acc, i| merge(rule, &acc, &versions[*i]));
                            outcomes.insert((format!("{rule:?}"), serde_json::to_string(&out).unwrap()));
                        }
                    }
                }
            }
        }
        assert_eq!(outcomes.len(), 3, "{outcomes:?}");
        // The hide that went to VRChat is the one kept.
        assert!(outcomes.iter().any(|(r, o)| r == "Tombstone" && o.contains("\"at_vrchat\":true")));
    }

    #[test]
    fn a_hide_wins_over_a_later_receipt_and_a_register_follows_the_clock() {
        let received_late = rec(50, "A", false, json!("again"));
        let hidden = rec(20, "B", true, Value::Null);
        assert!(merge(Rule::Tombstone, &received_late, &hidden).deleted);
        assert!(merge(Rule::Tombstone, &hidden, &received_late).deleted);
        assert!(!merge(Rule::Register, &hidden, &received_late).deleted);
        assert!(!merge(Rule::GrowOnly, &hidden, &received_late).deleted);
        assert_eq!(rule("dismissed"), Rule::GrowOnly);
        assert_eq!(rule("anything-new"), Rule::Register);
    }
}
