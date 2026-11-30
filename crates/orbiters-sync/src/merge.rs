//! What an item holds once opened, and how an operation applies to what is stored. Since round 4 (DESIGN-V2 A16) nothing
//! compares two devices' clocks: every write goes through the server's compare-and-set on the item's current version, so an
//! operation is applied on top of the value it was written over (re-read and applied again on a conflict). The order is the
//! server's; the rules say what an operation does to the value before it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An item's plaintext.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    /// What the item is about, as the devices know it ("boop:<id>", a watch's key…): the server sees only its keyed hash.
    pub source: String,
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
    /// A tombstone always beats a live version: an invite received, then hidden; a hide that also went to VRChat is kept so.
    Tombstone,
    /// The operation replaces the value, a deletion included: a friend alert changed, fired or stopped; a device's name.
    Register,
}

/// The rule of each kind (unknown kinds: the operation replaces the value).
pub fn rule(kind: &str) -> Rule {
    match kind {
        "dismissed" => Rule::GrowOnly,
        "invite" => Rule::Tombstone,
        _ => Rule::Register,
    }
}

fn at_vrchat(r: &Record) -> bool {
    r.body["at_vrchat"].as_bool().unwrap_or(false)
}

/// What `op` makes of the value `known` (none: nothing live).
pub fn apply(rule: Rule, known: Option<&Record>, op: &Record) -> Record {
    let Some(known) = known else { return op.clone() };
    match rule {
        Rule::GrowOnly => known.clone(),
        Rule::Tombstone => match (known.deleted, op.deleted) {
            // Hidden: a receipt again does not show it; a hide that reached VRChat replaces one that did not.
            (true, false) => known.clone(),
            (true, true) if at_vrchat(op) && !at_vrchat(known) => with_account(op, known),
            (true, true) => known.clone(),
            (false, true) => with_account(op, known),
            (false, false) => op.clone(),
        },
        Rule::Register => op.clone(),
    }
}

/// A hide keeps the VRChat account the receipt named, when it names none itself.
fn with_account(op: &Record, known: &Record) -> Record {
    let mut r = op.clone();
    if r.body["account"].is_null() && !known.body["account"].is_null() {
        r.body["account"] = known.body["account"].clone();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(deleted: bool, body: Value) -> Record {
        Record { v: 1, source: "s".into(), deleted, body }
    }

    #[test]
    fn a_hide_wins_over_a_receipt_before_or_after_it_and_keeps_its_account() {
        let receipt = rec(false, json!({ "account": "usr_a" }));
        let hide = rec(true, json!({ "at_vrchat": false }));
        let done = rec(true, json!({ "at_vrchat": true }));
        let hidden = apply(Rule::Tombstone, Some(&receipt), &hide);
        assert!(hidden.deleted);
        assert_eq!(hidden.body["account"], "usr_a");
        assert_eq!(apply(Rule::Tombstone, Some(&hidden), &receipt), hidden);
        assert_eq!(apply(Rule::Tombstone, Some(&hidden), &done).body["at_vrchat"], true);
        assert_eq!(apply(Rule::Tombstone, Some(&apply(Rule::Tombstone, Some(&hidden), &done)), &hide).body["at_vrchat"], true);
    }

    #[test]
    fn a_register_takes_the_operation_and_a_set_stays() {
        let a = rec(false, json!(1));
        let b = rec(true, json!(null));
        assert_eq!(apply(Rule::Register, Some(&a), &b), b);
        assert_eq!(apply(Rule::GrowOnly, Some(&a), &rec(false, json!(2))), a);
        assert_eq!(apply(Rule::Register, None, &a), a);
    }
}
