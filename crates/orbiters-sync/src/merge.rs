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
            // Hidden twice: the first hide stays (hiding again writes nothing).
            (true, true) => older.clone(),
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
