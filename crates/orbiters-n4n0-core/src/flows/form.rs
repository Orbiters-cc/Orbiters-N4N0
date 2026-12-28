//! How a flow is written down, so that one written today does the same in every later version, and one of a later version is never
//! misread here (batch 1239; docs/automation-format.md).
//!
//! Each block (what starts a flow, a check, a step) is written with its own version `v` and with every value, those left as they were
//! included: a new default changes nothing already written. What a released block does never changes: a block that is to behave
//! otherwise is a new version of it, a variant of its own named `tell_2`, written `"do": "tell", "v": 2`.
//!
//! A block this program does not know, whether by its name, its version, a value or a field, is kept exactly as it came
//! ([`Step::Later`] and its like): shown, written back as it was, never run.

use super::{Check, Flow, Start, Step, KIND};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};

/// What a block is: what starts a flow, a check, or a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sort {
    Start,
    Check,
    Step,
}

impl Sort {
    /// The field that holds a block's name.
    const fn tag(self) -> &'static str {
        match self {
            Sort::Start => "on",
            Sort::Check => "if",
            Sort::Step => "do",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Sort::Start => "start",
            Sort::Check => "check",
            Sort::Step => "step",
        }
    }
}

/// Every block of every version: its sort, its name, its version, and the kind of flow ([`KIND`]) that first had it. Nothing is ever
/// taken out or changed here.
pub const BLOCKS: &[(Sort, &str, u16, u32)] = &[
    (Sort::Start, "friend", 1, 1),
    (Sort::Start, "invite_request", 1, 1),
    (Sort::Start, "at", 1, 1),
    (Sort::Start, "every", 1, 1),
    (Sort::Start, "world", 1, 2),
    (Sort::Start, "someone", 1, 2),
    (Sort::Start, "my_status", 1, 2),
    (Sort::Start, "invited", 1, 2),
    (Sort::Start, "press", 1, 2),
    (Sort::Start, "parameter", 1, 3),
    (Sort::Start, "asked", 1, 4),
    (Sort::Start, "midi", 1, 5),
    (Sort::Start, "into", 1, 6),
    (Sort::Start, "osc", 1, 7),
    (Sort::Start, "frames", 1, 9),
    (Sort::Start, "ping", 1, 9),
    (Sort::Start, "freeze", 1, 9),
    (Sort::Start, "silent", 1, 9),
    (Sort::Start, "dropped", 1, 9),
    (Sort::Start, "pose", 1, 9),
    (Sort::Start, "said", 1, 9),
    (Sort::Check, "my_status", 1, 1),
    (Sort::Check, "more_than", 1, 1),
    (Sort::Check, "fewer_than", 1, 1),
    (Sort::Check, "present", 1, 1),
    (Sort::Check, "absent", 1, 1),
    (Sort::Check, "between", 1, 1),
    (Sort::Check, "days", 1, 1),
    (Sort::Check, "playing", 1, 1),
    (Sort::Check, "friend", 1, 2),
    (Sort::Check, "favourite", 1, 2),
    (Sort::Check, "theirs", 1, 2),
    (Sort::Check, "their_text", 1, 2),
    (Sort::Check, "with_me", 1, 2),
    (Sort::Check, "world", 1, 2),
    (Sort::Check, "avatar", 1, 2),
    (Sort::Check, "access", 1, 2),
    (Sort::Check, "switch", 1, 3),
    (Sort::Check, "my_text", 1, 5),
    (Sort::Check, "date", 1, 5),
    (Sort::Check, "osc", 1, 7),
    (Sort::Check, "frames", 1, 9),
    (Sort::Check, "ping", 1, 9),
    (Sort::Check, "silent", 1, 9),
    (Sort::Check, "pose", 1, 9),
    (Sort::Step, "tell", 1, 1),
    (Sort::Step, "sound", 1, 1),
    (Sort::Step, "status", 1, 1),
    (Sort::Step, "invite", 1, 1),
    (Sort::Step, "wait", 1, 3),
    (Sort::Step, "state", 1, 3),
    (Sort::Step, "avatar", 1, 3),
    (Sort::Step, "picture", 1, 3),
    (Sort::Step, "music", 1, 3),
    (Sort::Step, "parameter", 1, 3),
    (Sort::Step, "switch", 1, 3),
    (Sort::Step, "status_asked", 1, 4),
    (Sort::Step, "event", 1, 4),
    (Sort::Step, "idea", 1, 4),
    (Sort::Step, "update", 1, 4),
    (Sort::Step, "home", 1, 5),
    (Sort::Step, "status_text", 1, 5),
    (Sort::Step, "bio", 1, 5),
    (Sort::Step, "ask_invite", 1, 5),
    (Sort::Step, "answer", 1, 5),
    (Sort::Step, "bring", 1, 5),
    (Sort::Step, "discord", 1, 5),
    (Sort::Step, "close", 1, 5),
    (Sort::Step, "until", 1, 5),
    (Sort::Step, "loop", 1, 6),
    (Sort::Step, "if", 1, 6),
    (Sort::Step, "stop", 1, 6),
    (Sort::Step, "osc", 1, 7),
    (Sort::Step, "group", 1, 8),
    (Sort::Step, "sound_file", 1, 10),
];

/// The first released version of the app that runs each kind of flow.
pub const RELEASED: [(u32, &str); KIND as usize] = [(1, "0.3.18"), (2, "0.3.18"), (3, "0.3.18"), (4, "0.3.18"), (5, "0.3.18"), (6, "0.3.18"), (7, "0.3.18"), (8, "0.3.18"), (9, "0.3.18"), (10, "0.3.18")];

/// What an older kind of flow left out: from which kind on it is written, of which block (none: of the flow itself), the field
/// (`event.day`: the one inside another), and what leaving it out means, for ever.
const LEFT_OUT: &[(u32, Option<(Sort, &str)>, &str, &str)] = &[
    (1, None, "kind", "1"),
    (1, None, "name", "\"\""),
    (1, None, "only_if", "[]"),
    (1, None, "since", "0"),
    (1, None, "until", "null"),
    (1, None, "once", "false"),
    (1, None, "by", "\"me\""),
    (1, None, "made_at", "0"),
    (1, None, "stopped", "false"),
    (1, None, "ran", "0"),
    (1, None, "last", "null"),
    (1, Some((Sort::Start, "friend")), "contains", "null"),
    (1, Some((Sort::Start, "at")), "days", "[]"),
    (1, Some((Sort::Step, "tell")), "text", "\"\""),
    (2, None, "rest", "0"),
    (2, Some((Sort::Start, "my_status")), "to", "null"),
    (2, Some((Sort::Check, "friend")), "not", "false"),
    (2, Some((Sort::Check, "favourite")), "group", "null"),
    (2, Some((Sort::Check, "favourite")), "not", "false"),
    (2, Some((Sort::Check, "with_me")), "not", "false"),
    (2, Some((Sort::Check, "world")), "not", "false"),
    (2, Some((Sort::Check, "avatar")), "not", "false"),
    (2, Some((Sort::Check, "their_text")), "whole", "false"),
    (3, None, "otherwise", "[]"),
    (3, Some((Sort::Step, "parameter")), "turn", "false"),
    (4, Some((Sort::Start, "asked")), "takes", "null"),
    (4, Some((Sort::Step, "event")), "event.day", "null"),
    (4, Some((Sort::Step, "event")), "event.places", "[]"),
    (5, Some((Sort::Check, "my_text")), "whole", "false"),
    (5, Some((Sort::Check, "date")), "year", "null"),
    (5, Some((Sort::Step, "home")), "world", "null"),
    (5, Some((Sort::Step, "ask_invite")), "to", "null"),
    (5, Some((Sort::Step, "ask_invite")), "text", "\"\""),
    (5, Some((Sort::Step, "discord")), "text", "\"\""),
    (5, Some((Sort::Step, "discord")), "card", "false"),
];

/// The name a block goes by in the program: its own, with its version when that is not the first.
fn variant(name: &str, v: u64) -> String {
    if v == 1 { name.to_string() } else { format!("{name}_{v}") }
}

fn known(sort: Sort, name: &str, v: u64) -> bool {
    BLOCKS.iter().any(|b| b.0 == sort && b.1 == name && u64::from(b.2) == v)
}

fn version(block: &Map<String, Value>) -> Option<u64> {
    match block.get("v") {
        None => Some(1),
        Some(v) => v.as_u64(),
    }
}

/// `block`, as the program reads it, as it is written.
fn written(sort: Sort, mut block: Value) -> Value {
    if let Some(fields) = block.as_object_mut() {
        if let Some(own) = fields.get(sort.tag()).and_then(Value::as_str).map(str::to_string) {
            let found = BLOCKS.iter().find(|b| b.0 == sort && variant(b.1, u64::from(b.2)) == own);
            debug_assert!(found.is_some(), "{own} is in no table of blocks");
            let (name, v) = found.map_or((own.as_str(), 1), |b| (b.1, b.2));
            fields.insert(sort.tag().into(), name.into());
            fields.insert("v".into(), v.into());
        }
    }
    block
}

/// A written block as the program reads it; none: it does not know it.
fn readable(sort: Sort, block: &Value) -> Option<Value> {
    let mut fields = block.as_object()?.clone();
    let name = fields.get(sort.tag())?.as_str()?.to_string();
    let v = version(&fields).filter(|v| known(sort, &name, *v))?;
    fields.remove("v");
    fields.insert(sort.tag().into(), variant(&name, v).into());
    Some(Value::Object(fields))
}

/// Whether `all` holds everything `some` does, value for value. A version left out is the first.
fn holds(all: &Value, some: &Value) -> bool {
    match (all, some) {
        (Value::Object(a), Value::Object(s)) => s.iter().all(|(k, v)| a.get(k).is_some_and(|a| holds(a, v))),
        (Value::Array(a), Value::Array(s)) => a.len() == s.len() && a.iter().zip(s).all(|(a, s)| holds(a, s)),
        (a, s) => a == s,
    }
}

/// A block read, when nothing of it would be lost.
fn read_whole<T: Serialize>(sort: Sort, raw: &Value, parse: impl FnOnce(Value) -> serde_json::Result<T>) -> Option<T> {
    let block = parse(readable(sort, raw)?).ok()?;
    serde_json::to_value(&block).is_ok_and(|w| holds(&w, raw)).then_some(block)
}

macro_rules! block {
    ($ty:ty, $sort:expr) => {
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                if let Self::Later(raw) = self {
                    return raw.serialize(s);
                }
                // (The one the derive made, without what is said of versions here.)
                let plain = <$ty>::serialize(self, serde_json::value::Serializer).map_err(S::Error::custom)?;
                written($sort, plain).serialize(s)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let raw = Value::deserialize(d)?;
                if !raw.is_object() {
                    return Err(D::Error::custom("a block is an object")); // i18n: not shown
                }
                Ok(read_whole($sort, &raw, |v| <$ty>::deserialize(v)).unwrap_or(Self::Later(raw)))
            }
        }
    };
}

block!(Start, Sort::Start);
block!(Step, Sort::Step);

impl Serialize for Check {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Check::Later(raw) => raw.serialize(s),
            Check::Or { or } => json!({ "or": or }).serialize(s),
            _ => written(Sort::Check, Check::serialize(self, serde_json::value::Serializer).map_err(S::Error::custom)?).serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Check {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let Some(fields) = raw.as_object() else { return Err(D::Error::custom("a check is an object")) }; // i18n: not shown
        if let (1, Some(or)) = (fields.len(), fields.get("or")) {
            if let Ok(or) = serde_json::from_value(or.clone()) {
                return Ok(Check::Or { or: Box::new(or) });
            }
        }
        Ok(read_whole(Sort::Check, &raw, |v| Check::deserialize(v)).unwrap_or(Check::Later(raw)))
    }
}

/// `start.friend@1`: a block as a document names it.
fn named(sort: Sort, raw: &Value) -> String {
    let name = raw.get(sort.tag()).and_then(Value::as_str).unwrap_or("?");
    format!("{}.{name}@{}", sort.name(), raw.as_object().and_then(version).unwrap_or(0))
}

/// Whether this program has the block a document names so.
pub fn has(name: &str) -> bool {
    BLOCKS.iter().any(|b| format!("{}.{}@{}", b.0.name(), b.1, b.2) == name)
}

/// Every block in `value`, a flow or a part of one as it is written, the inner ones too.
pub fn blocks_in<'a>(value: &'a Value, found: &mut dyn FnMut(Sort, &'a Value)) {
    match value {
        Value::Object(fields) => {
            for sort in [Sort::Start, Sort::Check, Sort::Step] {
                if fields.get(sort.tag()).is_some_and(Value::is_string) {
                    found(sort, value);
                }
            }
            fields.values().for_each(|v| blocks_in(v, found));
        }
        Value::Array(all) => all.iter().for_each(|v| blocks_in(v, found)),
        _ => {}
    }
}

/// The blocks `flow` is made of, as a document names them, each with the version of the app that first ran it; none: not this one.
pub fn uses(flow: &Flow) -> std::collections::BTreeMap<String, Option<&'static str>> {
    let mut out = std::collections::BTreeMap::new();
    let whole = serde_json::to_value(flow).unwrap_or_default();
    for part in ["start", "only_if", "steps", "otherwise"] {
        let Some(part) = whole.get(part) else { continue };
        blocks_in(part, &mut |sort, raw| {
            // By what it says and not only by its name: one with a value or a field of a later version is not this one's either.
            let own = match sort {
                Sort::Start => <Start as Deserialize>::deserialize(raw).is_ok_and(|b| !matches!(b, Start::Later(_))),
                Sort::Check => <Check as Deserialize>::deserialize(raw).is_ok_and(|b| !matches!(b, Check::Later(_))),
                Sort::Step => <Step as Deserialize>::deserialize(raw).is_ok_and(|b| !matches!(b, Step::Later(_))),
            };
            let first = raw.get(sort.tag()).and_then(Value::as_str).zip(raw.as_object().and_then(version)).filter(|_| own);
            let first = first.and_then(|(name, v)| BLOCKS.iter().find(|b| b.0 == sort && b.1 == name && u64::from(b.2) == v)).map(|b| b.3);
            out.insert(named(sort, raw), first.and_then(|k| RELEASED.iter().find(|r| r.0 == k)).map(|r| r.1));
        });
    }
    out
}

fn left_out(fields: &mut Map<String, Value>, field: &str, means: &str) {
    match field.split_once('.') {
        Some((outer, inner)) => {
            if let Some(Value::Object(fields)) = fields.get_mut(outer) {
                left_out(fields, inner, means);
            }
        }
        None => {
            fields.entry(field).or_insert_with(|| serde_json::from_str(means).unwrap_or_default());
        }
    }
}

/// One step on the way of an older flow to today's: what the kind `from` left out is written as what leaving it out always meant.
fn forward(from: u32, flow: &mut Value) {
    fn fill(value: &mut Value, from: u32) {
        match value {
            Value::Object(fields) => {
                for sort in [Sort::Start, Sort::Check, Sort::Step] {
                    let Some(name) = fields.get(sort.tag()).and_then(Value::as_str).map(str::to_string) else { continue };
                    fields.entry("v").or_insert(1.into());
                    for (_, _, field, means) in LEFT_OUT.iter().filter(|l| l.0 == from && l.1 == Some((sort, name.as_str()))) {
                        left_out(fields, field, means);
                    }
                }
                fields.values_mut().for_each(|v| fill(v, from));
            }
            Value::Array(all) => all.iter_mut().for_each(|v| fill(v, from)),
            _ => {}
        }
    }
    let Some(fields) = flow.as_object_mut() else { return };
    for (_, _, field, means) in LEFT_OUT.iter().filter(|l| l.0 == from && l.1.is_none()) {
        left_out(fields, field, means);
    }
    for part in ["start", "only_if", "steps", "otherwise"] {
        if let Some(part) = fields.get_mut(part) {
            fill(part, from);
        }
    }
}

/// How long a flow's text may be and how deep it may go: a hostile one ends here, not in the program's stack.
pub const WRITTEN_MOST: usize = 512 * 1024;
const NESTED_MOST: usize = 48;

pub(super) fn nested(value: &Value) -> usize {
    match value {
        Value::Array(all) => 1 + all.iter().map(nested).max().unwrap_or(0),
        Value::Object(fields) => 1 + fields.values().map(nested).max().unwrap_or(0),
        _ => 0,
    }
}

/// A flow as it was written, by this version or an older one. None: it cannot be read here at all.
pub fn read(json: &str) -> Option<Flow> {
    if json.len() > WRITTEN_MOST {
        return None;
    }
    let mut value: Value = serde_json::from_str(json).ok().filter(|v| nested(v) <= NESTED_MOST)?;
    (1..=KIND).for_each(|kind| forward(kind, &mut value));
    let flow: Flow = serde_json::from_value(value.clone()).ok()?;
    // Something of the flow itself that is not known here would be lost, and may matter.
    let again = serde_json::to_value(&flow).ok()?;
    let lost = value.as_object()?.keys().any(|k| again.get(k).is_none());
    (!lost).then_some(flow)
}

impl Flow {
    /// Whether any of its blocks is of a later version: it is shown and kept, and never runs here.
    pub fn later(&self) -> bool {
        matches!(self.start, Start::Later(_)) || self.all_steps().any(|s| matches!(s, Step::Later(_))) || self.checks().any(|c| matches!(c, Check::Later(_)))
    }
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
